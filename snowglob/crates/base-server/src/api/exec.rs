//! Commands: where one runs, running it, streaming its output; files, history and services, which are sent the same way.
use super::*;

impl Api {
    /// Where a command runs, as the door said (`Exec::target`): `true` if on a machine for it alone.
    pub(super) fn target(&self, name: &str, target: Result<&Target, Fail>, key: &Arc<Key>) -> Result<(Arc<Cell>, bool), Fail> {
        let demo = Some(key).filter(|k| k.expires_unix.is_some());
        let target = target?;
        if let Target::Ephemeral(t) = target {
            return Ok((self.hub.ephemeral(&self.template(t)?, &[], key.owner())?, true));
        }
        let or_make = match target {
            Target::OrMake(w) => Some(w),
            _ => None,
        };
        self.hub.free(Some(name))?;
        match self.hub.cell(name) {
            Some(c) if demo.is_none() => {
                if or_make.is_some() {
                    self.not_a_visitors(&c)?;
                }
                Ok((c, false))
            }
            Some(_) => Ok((self.cell_for(name, demo)?, false)),
            None => match or_make {
                Some(w) => Ok((self.create(w.clone()?, Some(key))?.0, false)),
                None => self.cell(name).map(|c| (c, false)),
            },
        }
    }
    pub(super) fn read(&self, cell: &Arc<Cell>, path: &str) -> Result<FileOut, Fail> {
        let ch = Arc::new(Chan::default());
        cell.send(&self.hub, Msg::Read { path: path.into(), max: MAX_FILE, reply: ch.clone() }, Mode::Request);
        let (f, lsn) = self.wait(&ch)?;
        // A deleted machine has no files.
        self.commit(cell, if f.is_err() { lsn.max(cell.last_lsn.load(Relaxed)) } else { lsn })?;
        Ok(f)
    }
    /// Refuses what would have to be stored while nothing can be.
    pub(super) fn room(&self, cell: &Arc<Cell>, ephemeral: bool) -> Result<(), Fail> {
        calm(cell)?;
        if ephemeral || !cell.durable {
            return Ok(());
        }
        self.hub.writable()?;
        // A session that has used its share may go on: what comes out of a command is refused, so that it can still delete files.
        Ok(())
    }
    pub(super) fn value(&self, cell: &Arc<Cell>, kind: OpKind, t0: Instant) -> Reply {
        // Going back may be what ends a row of crashes.
        if !matches!(kind, OpKind::Undo(_) | OpKind::Checkout(..)) {
            calm(cell)?;
        }
        if cell.durable {
            self.hub.writable()?;
            // Going back needs no more than there is.
            let more = matches!(kind, OpKind::Put { .. } | OpKind::Branch(_));
            cell.share.no_growth().filter(|_| more).map_or(Ok(()), |why| fail(507, why))?;
        }
        let op = |reply| Msg::Op(Op { kind, timeout: Duration::from_secs(30), t0, stream: false, ephemeral: false, reply });
        self.ask(cell, op).map(|j| (200, j))
    }
    /// `p`: the port (None: all), as `port` said it.
    pub(super) fn stop_service(&self, cell: &Arc<Cell>, p: Option<u16>, port: &str) -> Result<J, Fail> {
        let mut j = self.ask(cell, |reply| Msg::StopService { port: p, reply })?;
        j.push("target", port);
        Ok(j)
    }
    /// Run one command and wait until its result may be shown.
    pub(super) fn run(&self, cell: &Arc<Cell>, call: Call, ephemeral: bool, t0: Instant) -> Result<(Box<Done>, u64), Fail> {
        let ch = Arc::new(Chan::default());
        let op = Op { kind: call.kind, timeout: call.timeout, t0, stream: false, ephemeral, reply: ch.clone() };
        cell.send(&self.hub, Msg::Op(op), Mode::Request);
        // Commands queue behind each other, so there is no useful bound here; the machine enforces
        // the command's own timeout.
        loop {
            let stops = self.hub.sched.quit.load(Relaxed);
            match ch.recv(if stops { LOOK / 20 } else { LOOK }) {
                Some(Out::Done(d)) => return self.settle(cell, d),
                // It came just before a crash: say how long.
                Some(Out::Val { r: Err(e), .. }) => {
                    if e.0 == 429 {
                        calm(cell)?; // it knows for how long
                    }
                    return Err(self.missing(cell, e));
                }
                Some(_) => {}
                None if stops => return fail(503, "shutting down"),
                None => {}
            }
        }
    }
    pub(super) fn settle(&self, cell: &Cell, d: Box<Done>) -> Result<(Box<Done>, u64), Fail> {
        let t = Instant::now();
        self.commit(cell, d.lsn)?;
        let wal = if d.lsn > 0 { t.elapsed().as_nanos() as u64 } else { 0 };
        let st = &self.hub.stats;
        st.execs.fetch_add(1, Relaxed);
        st.exec_ns.fetch_add(d.exec_ns, Relaxed);
        st.wal_ns.fetch_add(wal, Relaxed);
        Ok((d, wal))
    }
    pub(super) fn done_json(&self, name: &str, (d, wal): (Box<Done>, u64)) -> (J, impl Sized) {
        let mut j = obj! {
            "ok" => d.error.is_none(), "session_id" => name, "cwd" => d.cwd.as_str(),
            "result" => obj! {
                "exit_code" => d.code, "output" => d.output, "truncated" => d.truncated, "summon_us" => d.summon_ns / 1000, "exec_us" => d.exec_ns / 1000,
                "vanish_us" => d.vanish_ns / 1000, "wal_sync_us" => wal / 1000, "summon_ns" => d.summon_ns,
                "exec_ns" => d.exec_ns, "vanish_ns" => d.vanish_ns, "wal_sync_ns" => wal, "activation_epoch" => d.epoch,
                "disk_delta_kib" => d.disk_kib, "ram_delta_kib" => d.ram_kib,
                "transition" => if d.fresh { "template->running->asleep" } else { "asleep->running->asleep" },
                "mode_label" => "asleep", "icount" => d.icount,
            },
        };
        if let Some(e) = d.error {
            j.push("error", e);
        }
        (j, d.garbage)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stream<S: Read + Write>(
        &self,
        name: &str,
        cell: &Arc<Cell>,
        call: Call,
        ephemeral: bool,
        req: &Request,
        c: &mut Conn<S>,
        t0: Instant,
    ) {
        let sse = req.header("accept").is_some_and(|a| a.contains("text/event-stream"));
        let line = |kind: &str, j: &J| if sse { format!("event: {kind}\ndata: {j}\n\n") } else { format!("{j}\n") };
        let ch = Arc::new(Chan::default());
        let op = Op { kind: call.kind, timeout: call.timeout, t0, stream: true, ephemeral, reply: ch.clone() };
        cell.send_away(&self.hub, Msg::Op(op));
        c.start_stream(if sse { "text/event-stream" } else { "application/x-ndjson" });
        c.chunk("");
        let mut gone = false;
        loop {
            let m = ch.recv(Duration::from_secs(15));
            let (kind, j, garbage) = match m {
                Some(Out::Data { err, text, lsn }) => match self.commit(cell, lsn) {
                    Ok(()) => {
                        let k = if err { "stderr" } else { "stdout" };
                        (k, obj! {"type" => k, "data" => text}, None)
                    }
                    Err(e) => {
                        // Nothing after this may be shown either.
                        cell.send_away(&self.hub, Msg::Leave(ch.clone()));
                        ("exit", obj! {"type" => "exit", "ok" => false, "error" => e.1}, None)
                    }
                },
                Some(Out::Done(d)) => match self.settle(cell, d) {
                    Ok(d) => {
                        let (mut j, g) = self.done_json(name, d);
                        j.push("type", "exit");
                        ("exit", j, Some(g))
                    }
                    Err(e) => ("exit", obj! {"type" => "exit", "ok" => false, "error" => e.1}, None),
                },
                Some(Out::Val { r, .. }) => {
                    let e = r.err().map_or("internal error".into(), |e| self.missing(cell, e).1);
                    ("exit", obj! {"type" => "exit", "ok" => false, "error" => e}, None)
                }
                None if self.hub.sched.quit.load(Relaxed) => {
                    ("exit", obj! {"type" => "exit", "ok" => false, "error" => "shutting down"}, None)
                }
                None => {
                    // Keeps proxies from closing a quiet stream, and notices clients that left.
                    gone |= !c.chunk(if sse { ": \n\n" } else { "\n" });
                    (" ", J::Null, None)
                }
            };
            if kind != " " && !gone && !c.chunk(&line(kind, &j)) {
                gone = true;
            }
            if gone && kind != "exit" {
                // Nobody is listening any more; stop the command like a closed terminal would.
                cell.send_away(&self.hub, Msg::Leave(ch.clone()));
                return;
            }
            if kind == "exit" {
                c.end_stream();
                drop(garbage);
                return;
            }
        }
    }

    // ---- /api/console ----
}
