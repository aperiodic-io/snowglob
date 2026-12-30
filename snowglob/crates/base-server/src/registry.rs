//! Registries that the operator trusts (`snowglob registry`), and the logins for them.
//!
//! Clients choose images, so a pull does not visit private addresses: it would let a client ask the host's neighbours. A
//! registry of one's own usually is at such an address. Naming it here allows it, for this registry only and for wherever it
//! refers to. The list lies beside the data that the pulls are for, so each tenant has its own.
use std::path::{Path, PathBuf};

use crate::obj;
use crate::util::J;

pub struct Registry {
    pub host: String,
    pub login: Option<(String, String)>,
    pub plain_http: bool,
}
fn file(dir: &Path) -> PathBuf {
    dir.join("registries.json")
}
/// The host as images name it: `reg.example:5000`, `docker.io`.
fn host(s: &str) -> Result<String, String> {
    let bad = || format!("{s} is not the name of a registry; give a host as images have it, such as registry.example.com:5000");
    // A name that the parser does not take for a host would be a repository of Docker Hub.
    let r = snowglob_mold::Reference::parse(&format!("{s}/x")).ok().filter(|_| !s.contains('/')).ok_or_else(bad)?;
    if r.registry == "docker.io" && !s.eq_ignore_ascii_case("docker.io") {
        return Err(bad());
    }
    Ok(r.registry)
}

/// All that are listed. A file that cannot be read is an error: without its login a pull could get another image, or none.
pub fn list(dir: &Path) -> Result<Vec<Registry>, String> {
    let p = file(dir);
    let b = match std::fs::read(&p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("{}: {e}", p.display())),
    };
    let one = |r: &J| {
        let login = match (r.get("username"), r.get("password")) {
            (J::Null, J::Null) => None,
            (u, p) => Some((u.str()?.into(), p.str()?.into())),
        };
        Some(Registry { host: r.get("host").str()?.into(), login, plain_http: r.get("plain_http").bool() })
    };
    let j = J::parse(&b).ok().filter(|j| matches!(j.get("registries"), J::Arr(_)));
    j.and_then(|j| j.get("registries").arr().iter().map(one).collect())
        .ok_or_else(|| format!("{} is damaged; repair or remove it", p.display()))
}
fn save(dir: &Path, l: &[Registry]) -> Result<(), String> {
    let one = |r: &Registry| {
        let (u, p) = r.login.clone().unzip();
        obj! {"host" => r.host.as_str(), "username" => u, "password" => p, "plain_http" => r.plain_http}
    };
    let j = obj! {"registries" => l.iter().map(one).collect::<Vec<_>>()};
    crate::wal::write_atomic(&file(dir), j.to_string().as_bytes()).map_err(|e| format!("{}: {e}", file(dir).display()))
}
pub fn add(dir: &Path, name: &str, user: Option<String>, plain_http: bool) -> Result<(), String> {
    let host = host(name)?;
    if host == "docker.io" && plain_http {
        return Err("Docker Hub is not asked over plain HTTP".into());
    }
    let mut l = list(dir)?;
    let login = match user {
        Some(u) if u.is_empty() || u.contains(':') => return Err("a user name is not empty and has no ':'".into()),
        Some(u) => Some((u, password()?)),
        None => None,
    };
    l.retain(|r| r.host != host);
    l.push(Registry { host, login, plain_http });
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    save(dir, &l)
}
pub fn remove(dir: &Path, name: &str) -> Result<(), String> {
    let (host, mut l) = (host(name)?, list(dir)?);
    let n = l.len();
    l.retain(|r| r.host != host);
    if l.len() == n {
        Err(format!("{host} is not listed"))
    } else {
        save(dir, &l)
    }
}
/// From standard input, because arguments are visible to every user of the host. A terminal does not show it.
fn password() -> Result<String, String> {
    use std::io::IsTerminal;
    let tty = std::io::stdin().is_terminal();
    // SAFETY: all zeroes is a valid value, which the first call replaces; descriptor 0 is open.
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    let quiet = tty && unsafe { libc::tcgetattr(0, &mut t) } == 0;
    let set = |t: &libc::termios| unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, t) };
    if quiet {
        eprint!("Password or token: ");
        set(&libc::termios { c_lflag: t.c_lflag & !libc::ECHO, ..t });
    }
    let mut s = String::new();
    let r = std::io::stdin().read_line(&mut s);
    if quiet {
        set(&t);
        eprintln!();
    }
    r.map_err(|e| e.to_string())?;
    let s = s.trim_end_matches(['\r', '\n']);
    if s.is_empty() {
        Err("no password on standard input".into())
    } else {
        Ok(s.into())
    }
}

/// What the lists say about a pull of `image`. `login` is what the caller brought, which goes before a stored one.
pub fn apply(req: &mut snowglob_mold::PullRequest, known: &[Registry], login: Option<(String, String)>) {
    // An image without a valid name gets its error from the pull.
    let Ok(r) = snowglob_mold::Reference::parse(&req.image) else { return };
    let find = |h: &str| known.iter().find(|k| k.host.eq_ignore_ascii_case(h));
    let own = find(&r.registry);
    let login = login.or_else(|| own?.login.clone());
    // A mirror stands in for Docker Hub only while there is no login.
    let mirror = req.net.docker_mirror.as_deref().filter(|_| login.is_none() && r.registry == "docker.io").and_then(find);
    // The operator's own registries may be at addresses of their network; any other place a pull is sent to is judged as the
    // internet, whoever sends it there.
    req.net.private_origins = known.iter().filter(|k| k.host != "docker.io").map(|k| k.host.clone()).collect();
    if let Some(k) = mirror.or(own.filter(|k| k.host != "docker.io")) {
        req.net.plain_http = k.plain_http;
    }
    if let Some((username, password)) = login {
        req.auth = snowglob_mold::Auth::Basic { username, password };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::sync::Arc;

    /// A server on this host that answers each request with `answer(port of the other)` and counts them.
    fn serve(answer: impl Fn() -> String + Send + 'static) -> (u16, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (port, n) = (l.local_addr().unwrap().port(), Arc::new(AtomicUsize::new(0)));
        let seen = n.clone();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                seen.fetch_add(1, Relaxed);
                let _ = c.read(&mut [0; 4096]);
                let _ = c.write_all(answer().as_bytes());
            }
        });
        (port, n)
    }
    /// The operator lists a registry of their own network. That opens that registry, not every place it names: a redirect or a
    /// token server of a registry on the list is judged as any other, so that it can't send a pull to the metadata service or to a
    /// service of this host. A registry listed only for its login (ghcr.io with a token) would otherwise open the same.
    #[test]
    fn a_listed_registry_opens_itself_and_no_place_it_names() {
        let (other, reached) = serve(|| "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".into());
        let (port, asked) = serve(move || {
            format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{other}/v2/\r\nContent-Length: 0\r\n\r\n")
        });
        let host = format!("127.0.0.1:{port}");
        let mut req = snowglob_mold::PullRequest::new(format!("{host}/a/b:t"));
        req.timeout = Some(std::time::Duration::from_secs(10));
        apply(&mut req, &[Registry { host: host.clone(), login: None, plain_http: true }], None);
        let r = snowglob_mold::pull(&req);
        assert!(asked.load(Relaxed) > 0, "the listed registry was not asked: {:?}", r.err());
        assert_eq!(reached.load(Relaxed), 0, "a redirect of a listed registry reached another service of this host");
        assert!(matches!(r, Err(snowglob_mold::Error::Policy(_))), "{:?}", r.err());
        // Its blobs may be on another host the operator listed, as a registry with its own store has it.
        let other = Registry { host: format!("127.0.0.1:{other}"), login: None, plain_http: true };
        apply(&mut req, &[Registry { host: host.clone(), login: None, plain_http: true }, other], None);
        let _ = snowglob_mold::pull(&req);
        assert!(reached.load(Relaxed) > 0, "a host that the operator listed is not reached");
    }
}
