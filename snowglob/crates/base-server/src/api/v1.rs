//! The routes of /v1, in the order of `snowglob_base_edge::api::V1`: each takes what the door let through.
use super::*;

impl Api {
    /// `None` when the reply has already been sent. `s`: the parts of the path after `/v1`, for the rules of demo tokens.
    pub(super) fn data_plane<S: Read + Write>(&self, req: &Request, s: &[&str], v: V1, c: &mut Conn<S>, t0: Instant) -> Option<Reply> {
        let (key, _pass) = self.admit(req, c)?;
        let demo = key.expires_unix.is_some();
        if demo {
            if let Err(e) = door::routes::demo_may(&req.method, s) {
                return Some(Err(e));
            }
        }
        let demo_key = demo.then_some(&key);
        macro_rules! ok {
            ($e:expr) => {
                match $e {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                }
            };
        }
        let b = &req.body;
        Some(match v {
            V1::List => self.listing(),
            V1::Create => {
                let (cell, new) = ok!(Create::parse(b, demo).and_then(|w| self.create(w, Some(&key))));
                let core_cwd = cell.template.cwd.clone();
                let mut j = obj! {
                    "session_id" => cell.name.as_str(), "cwd" => core_cwd, "template" => cell.template.name.as_str(),
                    "fs_disk" => J::Null, "created" => new, "expires_after_s" => expires(&cell),
                };
                if !new {
                    if let Ok(st) = self.ask(&cell, Msg::Status) {
                        j = obj! {
                            "session_id" => cell.name.as_str(), "cwd" => st.get("cwd").str(), "template" => cell.template.name.as_str(), "expires_after_s" => expires(&cell),
                            "fs_disk" => J::Null, "created" => false,
                        };
                    }
                }
                Ok((200, j))
            }
            V1::Get(n) => self.cell(n).map(|c| (200, obj! {"session" => session_json(&c, durability(&self.hub, &c))})),
            V1::Delete(n) => self.delete_session(n).map(|_| (200, obj! {"deleted" => n})),
            V1::Exec(n) | V1::Rpc(n) => {
                // The control of a test (SNOWGLOB_PANIC_SERVER=1): the server itself panics on a request,
                // to see what of its stack reaches the log behind the walls.
                if snowglob_flake::switch("SNOWGLOB_PANIC_SERVER").is_ok() {
                    panic!("SNOWGLOB_PANIC_SERVER: the test asked the server to panic on a request");
                }
                let e = ok!(Exec::parse(b, n, matches!(v, V1::Rpc(_)), demo));
                let (cell, ephemeral) = ok!(self.target(n, e.target(), &key));
                ok!(self.room(&cell, ephemeral));
                let d = ok!(self.run(&cell, call(e.into_call()), ephemeral, t0));
                let (j, garbage) = self.done_json(n, d);
                c.json(200, &j);
                drop(garbage);
                return None;
            }
            V1::Stream(n) => {
                let e = ok!(Exec::parse(b, n, false, demo));
                let (cell, ephemeral) = ok!(self.target(n, e.target(), &key));
                ok!(self.room(&cell, ephemeral));
                self.stream(n, &cell, call(e.into_call()), ephemeral, req, c, t0);
                return None;
            }
            V1::Fork(n) => {
                let (parent, f) = (ok!(self.cell(n)), ok!(Fork::parse(b)));
                self.fork(&parent, f, &key).map(|j| (200, j))
            }
            V1::GetFile(n) => {
                let cell = ok!(self.cell_for(n, demo_key));
                let path = ok!(door::files::WorkPath::of(req.param("path").as_deref())).into_string();
                match ok!(self.read(&cell, &path)) {
                    Ok(data) => {
                        c.reply(200, "application/octet-stream", &[("X-Content-Type-Options", "nosniff".into())], &data);
                        return None;
                    }
                    Err(libc::EXDEV) => fail(400, format!("{path}: a link leads out of /work")),
                    Err(libc::ENOENT | libc::ENOTDIR) => fail(404, format!("{path}: no such file")),
                    Err(libc::EFBIG) => fail(413, format!("{path}: larger than 1 MiB")),
                    Err(e) => fail(400, format!("{path}: {}", crate::session::errno_name(e as i64))),
                }
            }
            V1::PutFile(n) => {
                let cell = ok!(self.cell_for(n, demo_key));
                let (path, data) = ok!(door::files::upload(req.param("path").as_deref(), b));
                self.value(&cell, OpKind::Put { path: path.into_string(), data }, t0)
            }
            V1::Branch(n) => {
                let cell = ok!(self.cell_for(n, demo_key));
                let name = ok!(door::versions::branch(b)).into_string();
                self.value(&cell, OpKind::Branch(name), t0)
            }
            V1::Checkout(n) => {
                let cell = ok!(self.cell_for(n, demo_key));
                let (name, strict) = ok!(door::versions::checkout(b));
                self.value(&cell, OpKind::Checkout(name.into_string(), strict), t0)
            }
            V1::Undo(n) => {
                let strict = ok!(door::versions::undo(b));
                self.cell_for(n, demo_key).and_then(|c| self.value(&c, OpKind::Undo(strict), t0))
            }
            V1::Interrupt(n) | V1::Park(n) => {
                if !b.is_empty() {
                    ok!(door::nothing(b));
                }
                let m = if matches!(v, V1::Park(_)) { Msg::Park } else { Msg::Interrupt };
                self.cell(n).and_then(|c| self.ask(&c, m)).map(|j| (200, j))
            }
            V1::Services(n) => self.cell(n).and_then(|c| self.ask(&c, Msg::Services)).map(|j| (200, j)),
            V1::SetService(n, port) => {
                let cell = ok!(self.cell(n));
                let (port, on) = ok!(door::services::timers(port, b));
                self.ask(&cell, |reply| Msg::Timers { port, sleep_through: on, reply }).map(|j| (200, j))
            }
            V1::StopService(n, port) => {
                let cell = ok!(self.cell(n));
                let which = ok!(door::services::which(port));
                self.stop_service(&cell, which, port).map(|j| (200, j))
            }
            V1::Status(n) => self.cell(n).and_then(|c| self.ask(&c, Msg::Status)).map(|mut j| {
                j.push("session_id", n);
                (200, j)
            }),
            V1::Disk => Ok((200, self.disk())),
            V1::Templates(t) => template_change(&t, &key).and_then(|_| self.templates(t, req)),
            V1::NoOperation(code) => fail(code, "no such operation"),
            V1::NoEndpoint => fail(404, "no such endpoint"),
        })
    }
}
