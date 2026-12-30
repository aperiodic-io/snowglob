//! API keys and tenants: the key file, which the server and `snowglob keys` share, and what a request shows for its sender. What the
//! keys are and may do is keys.rs, which reads no file.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::util::lock;
#[cfg(test)]
use std::{sync::atomic::Ordering::*, time::Duration};

pub use crate::keys::{now_s, tenants_in, valid_name, Key, Keys, Limits, Pass};

pub use snowglob_base_edge::api::console::token as login_key;
pub use snowglob_base_edge::auth::{shown, signs_in, Shown, COOKIE};

pub use snowglob_base_edge::auth::{mark, mark_of, Mark};
/// The keys of one tenant, and the file they are kept in.
pub struct Auth {
    keys: Keys,
    path: Option<PathBuf>,
    seen: Mutex<Option<Mark>>,
}
impl std::ops::Deref for Auth {
    type Target = Keys;
    fn deref(&self) -> &Keys {
        &self.keys
    }
}
impl Auth {
    pub fn open(dir: Option<&Path>, tenant: &str, limits: Limits) -> std::io::Result<Auth> {
        // A tenant's keys are apart from its data, where the front may read them and nothing else (`keys_of`).
        if let Some(d) = dir {
            snowglob_base_edge::front::move_keys(d, tenant)?;
            // Keys of an older tenant of this name are not this one's.
            snowglob_base_edge::front::claim_keys(d, tenant)?;
        }
        let path = dir.map(|d| snowglob_base_edge::front::keys_of(d, tenant));
        let a = Auth { keys: Keys::new(tenant, limits), path, seen: Mutex::new(None) };
        a.reload()?;
        Ok(a)
    }
    /// Pick up keys changed by `snowglob keys` while the server runs.
    pub fn reload(&self) -> std::io::Result<()> {
        let Some(p) = &self.path else { return Ok(()) };
        let Some(now) = mark(p) else { return Ok(()) };
        let mut seen = lock(&self.seen);
        if *seen == Some(now) {
            return Ok(());
        }
        self.keys.load(&std::fs::read(p)?)?;
        *seen = Some(now);
        Ok(())
    }
    /// Write the counters, and whatever was added by `add`.
    pub fn save(&self) -> std::io::Result<()> {
        let new = self.keys.all();
        self.change(|| self.keys.keep_unstored(new))
    }
    /// A new key that is stored. If that fails there is none. It may manage if it is an admin key.
    pub fn make(&self, label: &str, admin: bool) -> std::io::Result<(String, Arc<Key>)> {
        self.make_with(label, admin, admin)
    }
    /// The same, saying whether it may manage.
    pub fn make_with(&self, label: &str, admin: bool, manage: bool) -> std::io::Result<(String, Arc<Key>)> {
        let mut made = None;
        let r = self.change(|| made = Some(self.keys.add_with(label, admin, manage, None)));
        let (secret, k) = made.ok_or_else(|| std::io::Error::other("the key file can't be read"))?;
        if let Err(e) = r {
            self.keys.forget(&k.id);
            return Err(e);
        }
        Ok((secret, k))
    }
    pub fn revoke(&self, id: &str) -> std::io::Result<()> {
        self.change(|| self.keys.all().iter().filter(|k| k.id == id).for_each(|k| k.end()))
    }
    /// The one way to write the key file. The server and `snowglob keys` both do, so whoever does waits for the other, takes what is there, changes
    /// that and puts it back: nothing that was made or revoked in between is lost.
    fn change(&self, f: impl FnOnce()) -> std::io::Result<()> {
        use std::os::fd::AsRawFd;
        let Some(p) = &self.path else {
            f();
            return Ok(());
        };
        let mut seen = lock(&self.seen);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let l = crate::wal::create_private(&p.with_extension("lock"))?;
        // SAFETY: an open descriptor; closing it gives the lock back.
        while unsafe { libc::flock(l.as_raw_fd(), libc::LOCK_EX) } != 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
        match std::fs::read(p) {
            Ok(b) => self.keys.load(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        f();
        crate::wal::write_atomic(p, self.keys.dump().as_bytes())?;
        self.keys.stored();
        *seen = mark(p);
        Ok(())
    }
    /// Look at the file whenever a client comes with a key that nobody knows. For a thread that may open files.
    pub fn watch(&self) {
        loop {
            let n = self.keys.asked();
            let _ = self.reload();
            self.keys.answered(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_limits_and_persistence() {
        let d = std::env::temp_dir().join(format!("snowglob-auth-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let l = Limits { rps: 10.0, burst: 3.0, in_flight: 2, max_keys: 5 };
        let a = Auth::open(Some(&d), "t", l).unwrap();
        let (s, k) = a.add("x", false, None);
        a.save().unwrap();
        assert!(!std::fs::read_to_string(d.join("keys.json")).unwrap().contains(&s[s.len() - 40..]));
        let p1 = a.admit(&k).unwrap();
        let _p2 = a.admit(&k).unwrap();
        assert_eq!(a.admit(&k).err(), Some(1.0)); // in flight
        drop(p1);
        assert!(a.admit(&k).err().unwrap() <= 0.1); // bucket empty
        let b = Auth::open(Some(&d), "t", l).unwrap();
        let k2 = b.lookup(&s).unwrap();
        assert!(b.lookup("nope").is_none());
        // The same file read for another tenant yields nothing.
        assert!(Auth::open(Some(&d), "other", l).unwrap().lookup(&s).is_none());
        k2.active.store(false, Relaxed);
        assert!(b.lookup(&s).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }
    /// A key that `snowglob keys revoke` ended while the server runs stays ended when the server writes its counters next, also before
    /// it has noticed the change (second outside review, S5). The control: the server's memory written as it is, without the file
    /// read again first, brings the key back.
    #[test]
    fn a_revocation_beside_the_server_stays() {
        let d = std::env::temp_dir().join(format!("snowglob-auth-revoke-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let l = Limits { rps: 10.0, burst: 3.0, in_flight: 2, max_keys: 5 };
        let server = Auth::open(Some(&d), "t", l).unwrap();
        let (s, k) = server.make("x", false).unwrap();
        server.admit(&k).unwrap();
        // The command line, while the server runs.
        Auth::open(Some(&d), "t", l).unwrap().revoke(&k.id).unwrap();
        let file = d.join("keys.json");
        let revoked = std::fs::read(&file).unwrap();
        // The control first: the save reads the revocation into the memory.
        for control in [true, false] {
            std::fs::write(&file, &revoked).unwrap();
            if control {
                crate::wal::write_atomic(&file, server.keys.dump().as_bytes()).unwrap();
            } else {
                server.save().unwrap();
            }
            let again = Auth::open(Some(&d), "t", l).unwrap().lookup(&s).is_some();
            assert_eq!(again, control, "control {control}: the revoked key is good again");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    /// The server answers clients before every one of its threads has begun.
    #[test]
    fn a_key_names_its_tenant() {
        for t in ["acme", "admin", "admin_x", "a_b-c.d", "local"] {
            for admin in [false, true] {
                let a = Auth::open(None, t, Limits { rps: 1.0, burst: 1.0, in_flight: 1, max_keys: 1 }).unwrap();
                let (s, k) = a.add("x", admin, None);
                let (names, sure) = tenants_in(&s);
                assert!(names.contains(&t), "{s} of {t}: {names:?}");
                assert!(k.prefix.len() + 40 == s.len() && (t == "local" || sure || t == "admin"), "{s}");
                assert!(s.starts_with(if admin { "sg_admin_" } else { "sg_" }), "{s}");
                // A key of before 30 December 2026 has `mote` where a new one has `sg`, and names the same tenant until 1.0.
                let old = s.replacen("sg", "mote", 1);
                assert_eq!(tenants_in(&old), (names.clone(), sure), "{old}");
            }
        }
        // Older ones, and those of others, can be anybody's.
        for s in [
            format!("sg_{:048x}", 1),
            format!("sg_admin_{:048x}", 1),
            "sg_acme_123".into(),
            format!("mote_{:048x}", 1),
            format!("mote_admin_{:048x}", 1),
            "mote_acme_123".into(),
            "mote_../x_".to_string() + &"0".repeat(48),
            "".into(),
        ] {
            assert!(!tenants_in(&s).1, "{s}");
        }
    }
    #[test]
    fn a_new_key_waits_for_the_thread_that_looks() {
        let d = std::env::temp_dir().join(format!("snowglob-auth-look-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let l = Limits { rps: 10.0, burst: 3.0, in_flight: 2, max_keys: 5 };
        let server = Arc::new(Auth::open(Some(&d), "t", l).unwrap());
        let cli = Auth::open(Some(&d), "t", l).unwrap();
        let s = cli.add("x", false, None).0;
        cli.save().unwrap();
        // The control: a server that does not say that somebody will look refuses it.
        assert!(server.lookup(&s).is_none());
        server.will_watch();
        let w = server.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            w.watch()
        });
        assert!(server.lookup(&s).is_some());
        std::fs::remove_dir_all(d).unwrap();
    }
}
