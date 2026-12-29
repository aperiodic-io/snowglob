//! Which tenant a connection of a server with several tenants is for. The front process looks at the first request of a
//! connection without consuming it, finds the tenant that its key belongs to and hands the connection itself to that tenant's
//! worker (the server's front.rs, which starts and confines the processes). The choice is only a hint: workers check every request.
//!
//! A cookie names its tenant itself, and anybody can write a name. So each worker gets a tag at its start, which only we can
//! make, and puts it into the cookies it gives out. A name without its tag is no name: whoever sends one is served like
//! somebody without a key, and can't tell whether there is such a tenant. A worker that was taken over knows its own tag only.
//! The tag doesn't say that the cookie still counts. That only the worker knows, in memory, so without a worker none counts: a cookie
//! finds one that runs and starts none. A worker tells whoever comes with one that is over nothing (`Api::at_home`).
use snowglob_glint::say;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::api::console::token as login_key;
use crate::auth::{mark_of, shown, signs_in, Mark, Shown};
use crate::http::{first, Request, BUSY};
use crate::json::J;
use crate::util::{ct_eq, hex, hmac, lock, sha256};

/// Where a tenant's data lives below the data directory of a server with several tenants. No
/// tenant's directory contains another's, because each worker may access all of its own.
pub fn tenant_dir(root: &Path, tenant: &str) -> PathBuf {
    root.join("tenants").join(tenant)
}

/// What a worker reads from its link before anything else, and a cookie ends with.
pub const TAG: usize = 64;
/// The proof that we have named this tenant, for as long as this front runs.
pub fn tag(key: &[u8; 32], tenant: &str) -> String {
    hex(&hmac(key, tenant.as_bytes()))
}

/// Which tenant a key belongs to. Strangers may ask as often as they like, so nobody who has a good key waits for the disk on their account,
/// and what they cost doesn't grow with the number of tenants.
struct Keys {
    root: PathBuf,
    known: Mutex<Known>,
    /// When all tenants may be looked through again. Whoever does it holds this.
    due: Mutex<Instant>,
    /// Key files that were looked at, for the tests.
    looked: AtomicU64,
}
#[derive(Default)]
struct Known {
    /// SHA-256 of a key -> tenant.
    by_hash: HashMap<String, String>,
    /// Tenant -> its key file, and the keys that it brought.
    files: HashMap<String, (Mark, Vec<String>)>,
    /// Tenant -> how often its file was read. Only of tenants that have had one.
    times: HashMap<String, u64>,
}
/// A key file that was read, and how often it had been before.
struct Look {
    times: u64,
    new: Option<(Mark, Vec<String>)>,
}
/// A key file has some 300 bytes for each key. A tenant's process writes its own, and the front has its memory for all.
const KEYS_MAX: u64 = 16 << 20;
/// A key file and its mark. Only a plain file: at anything else we might wait for ever, or read what is another tenant's.
fn key_file(f: &Path) -> Option<(Mark, Vec<u8>)> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(f).ok()?;
    let m = f.metadata().ok().filter(|m| m.is_file())?;
    let mut b = vec![];
    f.take(KEYS_MAX + 1).read_to_end(&mut b).ok()?;
    Some((mark_of(&m)?, b))
}
impl Keys {
    fn new(root: PathBuf) -> Keys {
        Keys { root, known: Mutex::default(), due: Mutex::new(Instant::now()), looked: AtomicU64::new(0) }
    }
    /// Look at this tenant's key file, if it isn't the one that we know. Only keys that are good count.
    fn read(&self, tenant: &str) {
        // Once more only if another one was done meanwhile: it may have seen an older file than we did, or a newer one.
        while self.look(tenant).is_some_and(|l| !self.put(tenant, l)) {}
    }
    fn look(&self, tenant: &str) -> Option<Look> {
        self.looked.fetch_add(1, Relaxed);
        // Before the first look at the file: what others saw until here can't be newer.
        let times = lock(&self.known).times.get(tenant).copied().unwrap_or(0);
        let f = tenant_dir(&self.root, tenant).join("keys.json");
        let now = std::fs::symlink_metadata(&f).ok().filter(|m| m.is_file()).and_then(|m| mark_of(&m));
        if lock(&self.known).files.get(tenant).map(|f| &f.0) == now.as_ref() {
            return None;
        }
        let new = now.and_then(|_| key_file(&f)).map(|(mark, b)| {
            if b.len() as u64 > KEYS_MAX {
                say!(
                    tenant,
                    "keys",
                    "snowglob: the key file of tenant {tenant} is larger than {} MiB: none of its keys counts",
                    KEYS_MAX >> 20
                );
                return (mark, vec![]);
            }
            let j = J::parse(&b).unwrap_or(J::Null);
            // Only its own: its process skips the others (`Keys::load`), and its owner would get 401 from it.
            let good = j.get("keys").arr().iter().filter(|k| k.get("active").bool() && k.get("tenant").str() == Some(tenant));
            (mark, good.filter_map(|k| k.get("sha256").str().map(String::from)).collect())
        });
        Some(Look { times, new })
    }
    /// What was seen counts from now on, unless somebody else has read the file since: then false.
    fn put(&self, tenant: &str, l: Look) -> bool {
        let mut k = lock(&self.known);
        if k.times.get(tenant).copied().unwrap_or(0) != l.times {
            return false;
        }
        k.times.insert(tenant.into(), l.times + 1);
        for h in k.files.remove(tenant).map(|f| f.1).unwrap_or_default() {
            if k.by_hash.get(&h).is_some_and(|t| t == tenant) {
                k.by_hash.remove(&h);
            }
        }
        if let Some(f) = l.new {
            for h in &f.1 {
                // A tenant's process writes its own file. It can't take over a key that another one has.
                k.by_hash.entry(h.clone()).or_insert_with(|| tenant.into());
            }
            k.files.insert(tenant.into(), f);
        }
        true
    }
    /// Look at the files of all tenants. That takes the longer the more there are, so it is done for a hundredth of the time at most.
    fn sweep(&self) {
        // Whoever comes while another does it doesn't wait: that would be a way to keep all threads busy.
        let Ok(mut due) = self.due.try_lock() else { return };
        let t = Instant::now();
        if t < *due {
            return;
        }
        for e in std::fs::read_dir(self.root.join("tenants")).into_iter().flatten().flatten() {
            if let Some(n) = e.file_name().to_str().filter(|n| crate::api::valid_name(n)) {
                self.read(n);
            }
        }
        *due = Instant::now() + (t.elapsed() * 100).max(Duration::from_millis(100));
    }
    fn tenant_of(&self, secret: &str) -> Option<String> {
        let h = hex(&sha256(secret.as_bytes()));
        // Keys that we make say whose they are, and are nobody else's, whatever another file says and however early it was read.
        let (names, sure) = crate::keys::tenants_in(secret);
        let find = || lock(&self.known).by_hash.get(&h).filter(|t| !sure || names.contains(&t.as_str())).cloned();
        if let Some(t) = find() {
            // It may have been revoked since. Somebody who only has a key like that gets no process started.
            self.read(&t);
            return find();
        }
        // Keys can be new: then one file tells.
        for &t in &names {
            self.read(t);
        }
        if !sure && find().is_none() {
            self.sweep();
        }
        find()
    }
}
/// Which tenant a connection is for.
pub struct Tenants {
    root: PathBuf,
    /// Makes the tags. The starter has it too, nobody else.
    seal: [u8; 32],
    keys: Keys,
}
impl Tenants {
    pub fn new(root: PathBuf, seal: [u8; 32]) -> Tenants {
        Tenants { keys: Keys::new(root.clone()), root, seal }
    }
    /// Look at the key files of all tenants, as far as `Keys::sweep` may now.
    pub fn sweep(&self) {
        self.keys.sweep();
    }
    /// Whose request this is, if it shows that, and whether it shows a key that is good now.
    pub fn tenant(&self, r: &Request) -> Option<(String, bool)> {
        if signs_in(r) {
            // The control of a test (PK_TWICE=raw): the key is searched for in the bytes of the body, as S3 of the first outside
            // review found the front, so that the front and the server can read two different keys.
            if snowglob_flake::switch("PK_TWICE").is_ok_and(|v| v == "raw") {
                let b = std::str::from_utf8(&r.body).ok()?;
                let k = &b[b.find("mote_")?..];
                return Some((self.keys.tenant_of(&k[..k.find('"').unwrap_or(k.len())])?, true));
            }
            return Some((self.keys.tenant_of(login_key(&J::parse(&r.body).ok()?)?)?, true));
        }
        match shown(r)? {
            Shown::Key(k) => Some((self.keys.tenant_of(k)?, true)),
            Shown::Cookie(c) => {
                let (t, proof) = named(c)?;
                // The control of a test (PK_COOKIENAME=1): the name is believed without its tag, as S1 of the first outside review found it.
                let ours = ct_eq(tag(&self.seal, t).as_bytes(), proof.as_bytes()) || snowglob_flake::switch("PK_COOKIENAME").is_ok();
                // The disk is asked only about names that we have given out. A deleted tenant's worker may still run.
                (ours && tenant_dir(&self.root, t).is_dir()).then(|| (t.to_string(), false))
            }
        }
    }
    /// Find the tenant of a connection, and `give` it to that tenant's process: `give(tenant, connection, start)` starts one if `start`
    /// and there is none, and otherwise says whether there was one.
    pub fn route(&self, mut s: TcpStream, give: impl Fn(&str, &TcpStream, bool) -> io::Result<bool>) {
        let Some(head) = peek(&s) else { return };
        let r = first(&head);
        if r.as_ref().is_some_and(|(r, whole)| !whole && signs_in(r)) {
            // We can't tell whose key it is, and no tenant's process may be asked about another's.
            const LATE: &[u8] = b"HTTP/1.1 411 Length Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = s.write_all(LATE);
            let _ = s.read(&mut [0; 4096]);
            return;
        }
        // Without a usable credential there is still the site, and somebody has to say 400 or 401.
        let local = || ("local".to_string(), true);
        let (mut tenant, start) = r.and_then(|(r, _)| self.tenant(&r)).unwrap_or_else(local);
        let mut given = give(&tenant, &s, start);
        if let Ok(false) = given {
            tenant = local().0;
            given = give(&tenant, &s, true);
        }
        if let Err(e) = given {
            say!(&tenant, "refused", "snowglob: tenant {tenant}: {e}");
            let _ = s.write_all(BUSY);
            let _ = s.read(&mut [0; 4096]);
        }
    }
}

/// The tenant a cookie names, and what is to prove it.
fn named(cookie: &str) -> Option<(&str, &str)> {
    let (t, proof) = (cookie.split_once('~')?.0, cookie.rsplit_once('~')?.1);
    crate::api::valid_name(t).then_some((t, proof))
}
/// The first request as far as we need it, left unread in the socket. The door saw it already.
fn peek(s: &TcpStream) -> Option<Vec<u8>> {
    let mut b = vec![0; crate::http::PEEK];
    let n = s.peek(&mut b).ok().filter(|&n| n > 0)?;
    b.truncate(n);
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `n` tenants with a key file each, below a directory of its own.
    fn tenants(name: &str, n: usize) -> PathBuf {
        let root = std::env::temp_dir().join(format!("snowglob-front-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for i in 0..n {
            let d = tenant_dir(&root, &format!("t{i}"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(
                d.join("keys.json"),
                format!(
                    "{{\"keys\":[{{\"sha256\":\"{}\",\"active\":true,\"tenant\":\"t{i}\"}}]}}",
                    hex(&sha256(format!("mote_{i:048x}").as_bytes()))
                ),
            )
            .unwrap();
        }
        root
    }
    /// Who read a key file before a key in it was revoked, and is slow, doesn't bring the key back when others know better.
    #[test]
    fn an_old_look_brings_no_revoked_key_back() {
        let root = tenants("old-look", 1);
        let (k, file) = (Keys::new(root.clone()), tenant_dir(&root, "t0").join("keys.json"));
        let key = format!("mote_{:048x}", 0);
        for known in [false, true] {
            if known {
                k.read("t0");
                assert_eq!(k.tenant_of(&key).as_deref(), Some("t0"));
                // Another mark, so that the slow one has something to bring.
                std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + " ").unwrap();
            }
            let good = std::fs::read(&file).unwrap();
            let slow = k.look("t0").expect("a file that isn't known");
            std::fs::write(&file, "{\"keys\":[]}").unwrap();
            k.read("t0");
            assert!(!k.put("t0", slow), "what is older than what we know counts");
            assert!(lock(&k.known).by_hash.is_empty(), "the revoked key is good again");
            assert_eq!(k.tenant_of(&key), None);
            std::fs::write(&file, good).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    /// Keys that nobody has cost the same with few tenants and with many: looking at every tenant's file for each would let a stranger keep
    /// the front busy. A key that names its tenant is looked for there and nowhere else.
    #[test]
    fn strangers_do_not_have_all_tenants_looked_through() {
        const N: usize = 3000;
        let root = tenants("strangers", N);
        let k = Keys::new(root.clone());
        k.sweep();
        let all = |since: u64| k.looked.load(Relaxed) - since;
        assert_eq!(all(0), N as u64);
        let (t, mut asked) = (Instant::now(), 0);
        while t.elapsed() < Duration::from_secs(1) {
            asked += 1;
            assert_eq!(k.tenant_of(&format!("mote_{:048x}", u64::MAX - asked)), None);
        }
        // Without a limit that knows how long it takes it was ten times in this second.
        assert!(asked > 1000 && all(N as u64) - asked <= 3 * N as u64, "{asked} keys had {} files looked at", all(N as u64));
        let before = k.looked.load(Relaxed);
        for i in 0..1000 {
            assert_eq!(k.tenant_of(&format!("mote_t{i}_{:048x}", 7)), None);
        }
        assert!(all(before) <= 2000);
        // Those that are good are known, also without a name in them, and end with their file.
        assert_eq!(k.tenant_of(&format!("mote_{:048x}", 17)).as_deref(), Some("t17"));
        std::fs::remove_file(tenant_dir(&root, "t17").join("keys.json")).unwrap();
        assert_eq!(k.tenant_of(&format!("mote_{:048x}", 17)), None);
        std::fs::remove_dir_all(root).unwrap();
    }
    /// A tenant's process writes its key file itself: what it puts there is no way to another's keys, nor to the front's memory.
    #[test]
    fn only_a_plain_key_file_of_a_sensible_size_counts() {
        let root = tenants("plain", 2);
        let (mine, other) = (tenant_dir(&root, "t0").join("keys.json"), tenant_dir(&root, "t1").join("keys.json"));
        std::fs::remove_file(&mine).unwrap();
        std::os::unix::fs::symlink(&other, &mine).unwrap();
        let k = Keys::new(root.clone());
        k.read("t0");
        assert_eq!(lock(&k.known).by_hash.len(), 0, "read another tenant's keys as its own");
        std::fs::remove_file(&mine).unwrap();
        let mut b = std::fs::read_to_string(&other).unwrap().replace("\"t1\"", "\"t0\"").into_bytes();
        b.resize(KEYS_MAX as usize + 1, b' ');
        std::fs::write(&mine, &b).unwrap();
        k.read("t0");
        assert_eq!(lock(&k.known).by_hash.len(), 0);
        // The control: one byte less counts.
        b.truncate(KEYS_MAX as usize);
        std::fs::write(&mine, &b).unwrap();
        k.read("t0");
        assert_eq!(lock(&k.known).by_hash.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
    /// A key counts for the tenant whose file has it only if it is that tenant's: its process skips the others (`Keys::load`), so the
    /// front would hand their owner's connections to a process that can only say 401. Here a copy of t1's key in t0's file, read
    /// first. The control: t1's key is t1's.
    #[test]
    fn a_key_of_another_tenant_in_a_file_does_not_count() {
        let root = tenants("copied", 2);
        let (mine, other) = (tenant_dir(&root, "t0").join("keys.json"), tenant_dir(&root, "t1").join("keys.json"));
        std::fs::write(&mine, std::fs::read(&other).unwrap()).unwrap();
        let k = Keys::new(root.clone());
        k.read("t0");
        k.read("t1");
        assert_eq!(k.tenant_of(&format!("mote_{:048x}", 1)).as_deref(), Some("t1"), "t0 took t1's key");
        std::fs::remove_dir_all(root).unwrap();
    }
    /// A key in our own format names its tenant, and goes nowhere else: also when another tenant's file has its hash and says that the
    /// key is its own, and is read first. The control: a key without a name in it goes to whoever has it.
    #[test]
    fn a_key_that_names_its_tenant_goes_only_there() {
        let root = tenants("named", 2);
        let mine = tenant_dir(&root, "t0").join("keys.json");
        let (named, plain) = (format!("mote_t1_{:048x}", 5), format!("mote_{:048x}", 6));
        let line = |k: &str| format!("{{\"sha256\":\"{}\",\"active\":true,\"tenant\":\"t0\"}}", hex(&sha256(k.as_bytes())));
        std::fs::write(&mine, format!("{{\"keys\":[{},{}]}}", line(&named), line(&plain))).unwrap();
        let k = Keys::new(root.clone());
        k.read("t0");
        assert_eq!(k.tenant_of(&named), None, "t0 took a key that names t1");
        assert_eq!(k.tenant_of(&plain).as_deref(), Some("t0"), "the control");
        std::fs::remove_dir_all(root).unwrap();
    }
    /// A tenant's own tag proves its own name only: renamed in the cookie, it would open another tenant's process (S1 by another
    /// road, found by a review with a tag that ignored the name).
    #[test]
    fn a_tag_counts_only_for_its_own_name() {
        let root = tenants("tag-name", 2);
        let t = Tenants::new(root.clone(), [7; 32]);
        let ask = |c: String| t.tenant(&first(format!("GET / HTTP/1.1\r\nCookie: mote_session={c}\r\n\r\n").as_bytes()).unwrap().0);
        let own = tag(&[7; 32], "t0");
        assert_eq!(ask(format!("t0~00~{own}")), Some(("t0".into(), false)), "the control: its own name with its tag");
        assert_eq!(ask(format!("t1~00~{own}")), None, "t0's tag opened t1");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn finds_credentials() {
        let f = |s: &str| {
            let Some((r, whole)) = first(s.as_bytes()) else { return "nothing".into() };
            if signs_in(&r) {
                return format!("signs in {whole} {:?}", J::parse(&r.body).ok().and_then(|b| login_key(&b).map(String::from)));
            }
            match shown(&r) {
                Some(Shown::Key(k)) => format!("key {k}"),
                Some(Shown::Cookie(c)) => format!("cookie {:?}", named(c)),
                None => "none".into(),
            }
        };
        assert_eq!(f("GET / HTTP/1.1\r\nauthorization: Bearer mote_1\r\n\r\n"), "key mote_1");
        assert_eq!(f("GET / HTTP/1.1\r\nauthorization: Basic mote_1\r\n\r\n"), "key ");
        assert_eq!(f("GET / HTTP/1.1\r\nCookie: a=b; mote_session=acme~00~11\r\n\r\n"), "cookie Some((\"acme\", \"11\"))");
        assert_eq!(f("GET / HTTP/1.1\r\nCookie: mote_session=../x~00\r\n\r\n"), "cookie None");
        let key = "{\"token\":\"mote_admin_7\"}";
        let yes = "signs in true Some(\"mote_admin_7\")";
        assert_eq!(f(&format!("POST /api/console/login HTTP/1.1\r\nContent-Length: 24\r\n\r\n{key}")), yes);
        assert_eq!(f(&format!("POST /api/console/login HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n18\r\n{key}\r\n0\r\n\r\n")), yes);
        assert_eq!(f(&format!("POST /api/console/login HTTP/1.1\r\nContent-Length: 25\r\n\r\n{key}")), "signs in false None");
        assert_eq!(f("POST /v1/sessions HTTP/1.1\r\nContent-Length: 20\r\n\r\n{\"x\":\"mote_admin_7\"}"), "none");
        assert_eq!(f("GET / HTTP/1.1\r\nauthorization: Bearer mote_1\r\n"), "nothing");
        assert_eq!(f("GET / HTTP/1.1\r\nCookie: a=b\r\nCookie: a=b\r\n\r\n"), "nothing");
    }
}
