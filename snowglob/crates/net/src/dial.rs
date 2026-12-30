//! From a name to a socket: resolve, check, log, connect, on a thread of its own.
use serde_json::json;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::addr::own_addresses;
use crate::audit::{object, Audit, Most, No, Sure};
use crate::{Effective, Refused, Target};

/// Turns a name into addresses. The answers are not trusted.
pub trait Resolver: Send + Sync {
    fn lookup(&self, name: &str) -> io::Result<Vec<IpAddr>>;
}
/// The host's resolver.
pub struct System;
impl Resolver for System {
    fn lookup(&self, name: &str) -> io::Result<Vec<IpAddr>> {
        // The final dot keeps the host's search domains out.
        Ok((format!("{name}."), 0).to_socket_addrs()?.map(|a| a.ip()).collect())
    }
}

/// How many addresses of one name are tried.
const TRIES: usize = 4;

pub struct Dial {
    pub policy: Effective,
    pub target: Target,
    pub port: u16,
    pub rule: String,
    pub session: String,
    pub timeout: Duration,
    pub most: Most,
}
impl Dial {
    pub fn run(&self, resolver: &dyn Resolver, audit: &Mutex<Audit>) -> Result<(TcpStream, IpAddr), Refused> {
        let end = Instant::now() + self.timeout;
        let all = match &self.target {
            Target::Ip(a) => vec![*a],
            Target::Name(n) if self.policy.pinned(n).is_some() => self.policy.pinned(n).cloned().unwrap_or_default(),
            Target::Name(n) => resolver.lookup(n.as_str()).map_err(|_| Refused::NoSuchHost)?,
        };
        if all.is_empty() {
            return Err(Refused::NoSuchHost);
        }
        // Not being able to tell what is ours counts as not being allowed.
        let own = own_addresses().map_err(|_| Refused::Blocked)?;
        let mut good: Vec<IpAddr> = all.into_iter().filter(|a| self.policy.allows_address(*a, self.port, &own)).collect();
        good.dedup();
        good.truncate(TRIES);
        let mut last = Refused::Blocked;
        for (i, ip) in good.iter().enumerate() {
            let left = end.saturating_duration_since(Instant::now()) / (good.len() - i) as u32;
            if left.is_zero() {
                return Err(Refused::TimedOut);
            }
            let line = object(json!({
                "name": self.target.to_string(), "ip": ip.to_string(), "port": self.port,
                "rule": self.rule, "policy": self.policy.hash(),
            }));
            // On disk before the connection is made, and the log is let go while the disk takes its time: the broker writes to it too.
            let mut a = audit.lock().unwrap_or_else(|e| e.into_inner());
            a.note(Instant::now(), &self.session, "open", line, &[], self.most, Sure::Written).map_err(|e| match e {
                No::Disk => Refused::Audit,
                No::Many => Refused::Many,
            })?;
            // Also when it was only counted: the line it is counted in may be on its way to disk in another thread.
            let pending = a.unsure().then(|| a.to_sync());
            drop(a);
            if let Some(p) = pending {
                let upto = p.as_ref().map_or(0, |p| p.upto);
                let r = p.and_then(|p| p.sync());
                let mut a = audit.lock().unwrap_or_else(|e| e.into_inner());
                if r.is_err() {
                    a.sync_failed();
                    return Err(Refused::Audit);
                }
                a.synced_to(upto);
            }
            let to = SocketAddr::new(*ip, self.port);
            last = match TcpStream::connect_timeout(&to, left) {
                Ok(s) => match s.peer_addr() {
                    Ok(p) if p.ip() == *ip && s.set_nonblocking(true).is_ok() => {
                        let _ = s.set_nodelay(true);
                        return Ok((s, *ip));
                    }
                    _ => Refused::Unreachable,
                },
                Err(e) => match e.kind() {
                    ErrorKind::ConnectionRefused => Refused::Refused,
                    ErrorKind::TimedOut | ErrorKind::WouldBlock => Refused::TimedOut,
                    _ => Refused::Unreachable,
                },
            };
        }
        Err(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Name, Operator, Policy};
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn no_log_no_connection() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let op = Operator::parse(&format!(r#"{{"permit_host":["{}"]}}"#, l.local_addr().unwrap())).unwrap();
        let d = Dial {
            policy: Effective::new(Arc::new(op), Policy::parse("{}").unwrap()).unwrap(),
            target: Target::Ip("127.0.0.1".parse().unwrap()),
            port: l.local_addr().unwrap().port(),
            rule: String::new(),
            session: String::new(),
            timeout: Duration::from_secs(5),
            most: Most::default(),
        };
        assert_eq!(d.run(&System, &Mutex::new(crate::audit::full())).unwrap_err(), Refused::Audit);
        assert!(l.accept().is_err());
        let p = std::env::temp_dir().join(format!("snowglob-net-dial-{}", std::process::id()));
        assert!(d.run(&System, &Mutex::new(Audit::open(&p).unwrap())).is_ok());
        assert!(l.accept().is_ok());
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn unresolvable_names() {
        struct None_;
        impl Resolver for None_ {
            fn lookup(&self, _: &str) -> io::Result<Vec<IpAddr>> {
                Ok(vec![])
            }
        }
        let d = Dial {
            policy: Effective::new(Arc::new(Operator::parse("{}").unwrap()), Policy::parse("{}").unwrap()).unwrap(),
            target: Target::Name(Name::parse(b"a.invalid").unwrap()),
            port: 1,
            rule: String::new(),
            session: String::new(),
            timeout: Duration::from_secs(5),
            most: Most::default(),
        };
        assert_eq!(d.run(&None_, &Mutex::new(crate::audit::full())).unwrap_err(), Refused::NoSuchHost);
    }
}
