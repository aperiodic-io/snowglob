//! Who may be reached. The operator's file sets the maximum; every layer above it can only narrow.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;

use crate::addr::{never, plain, Cidr, Guard};
use crate::audit::Keep;
use crate::limits::{Limits, SESSION};
use crate::secret::{Entry, Secret};
use crate::{Name, Refused, Target};

/// Mail ports, which nobody needs from a sandbox except to send spam.
const NEVER_PORTS: [u16; 4] = [0, 25, 465, 587];
/// Layers of forks of forks that narrowed their policy.
const MAX_LAYERS: usize = 16;
/// Longest operator's file; it must fit into one message.
const TEXT_MAX: usize = 256 << 10;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleText {
    host: Option<String>,
    cidr: Option<String>,
    preset: Option<String>,
    ports: Option<Vec<u16>>,
    #[serde(default)]
    plain: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyText {
    #[serde(default)]
    allow: Vec<RuleText>,
    #[serde(default)]
    limits: Limits,
    #[serde(default)]
    secrets: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OperatorText {
    #[serde(default)]
    allow: Vec<RuleText>,
    #[serde(default)]
    limits: Limits,
    #[serde(default)]
    total: Limits,
    #[serde(default)]
    deny: Vec<String>,
    #[serde(default)]
    permit_private: Vec<String>,
    #[serde(default)]
    permit_host: Vec<String>,
    #[serde(default)]
    secrets: Vec<Entry>,
    #[serde(default)]
    hosts: BTreeMap<String, Vec<IpAddr>>,
    #[serde(default)]
    audit: Keep,
}

#[derive(Clone, Debug)]
enum Host {
    Exact(Name),
    Under(Name),
    Net(Cidr),
}
#[derive(Clone, Debug)]
struct Rule {
    host: Host,
    ports: Vec<u16>,
    plain: bool,
}
impl Rule {
    fn covers(&self, t: &Target) -> bool {
        match (&self.host, t) {
            (Host::Exact(h), Target::Name(n)) => h == n,
            (Host::Under(h), Target::Name(n)) => n.directly_under(h),
            (Host::Net(c), Target::Ip(a)) => c.contains(plain(*a)),
            _ => false,
        }
    }
}

/// An object, that is: serde would take an array for one too.
fn object<'a, T: Deserialize<'a>>(json: &'a str) -> Result<T, String> {
    if !json.trim_start().starts_with('{') {
        return Err("a policy is a JSON object".into());
    }
    serde_json::from_str(json).map_err(|e| e.to_string())
}
fn preset(name: &str) -> Option<&'static [&'static str]> {
    const GITHUB: &[&str] = &["github.com", "codeload.github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
    const RISE: &[&str] = &["pypi.riseproject.dev", GITHUB[0], GITHUB[1], GITHUB[2], GITHUB[3]];
    Some(match name {
        "pypi" => &["pypi.org", "files.pythonhosted.org"],
        "npm" => &["registry.npmjs.org"],
        "github" => GITHUB,
        "rise" => RISE,
        _ => return None,
    })
}
fn rules(texts: Vec<RuleText>) -> Result<Vec<Rule>, String> {
    let name = |s: &str| Name::parse(s.as_bytes()).ok_or(format!("{s:?} is not a host name (at least two ASCII labels)"));
    let mut out = Vec::new();
    for t in texts {
        let ports = t.ports.unwrap_or(vec![443]);
        if let Some(p) = ports.iter().find(|p| NEVER_PORTS.contains(p)) {
            return Err(format!("port {p} is never allowed"));
        }
        if ports.is_empty() {
            return Err("a rule without ports allows nothing".into());
        }
        let hosts = match (t.host, t.cidr, t.preset) {
            (Some(h), None, None) => match h.strip_prefix("*.") {
                Some(rest) => vec![Host::Under(name(rest)?)],
                None => vec![Host::Exact(name(&h)?)],
            },
            (None, Some(c), None) => vec![Host::Net(Cidr::parse(&c).ok_or(format!("{c:?} is not a network such as 192.0.2.0/24"))?)],
            (None, None, Some(p)) => {
                let l = preset(&p).ok_or(format!("there is no preset {p:?}"))?;
                l.iter().map(|h| name(h).map(Host::Exact)).collect::<Result<_, _>>()?
            }
            _ => return Err("a rule needs exactly one of host, cidr, preset".into()),
        };
        // There is no server name to check for an address.
        out.extend(hosts.into_iter().map(|host| Rule { plain: t.plain || matches!(host, Host::Net(_)), host, ports: ports.clone() }));
    }
    Ok(out)
}

/// What a session asked for.
#[derive(Debug)]
pub struct Policy {
    rules: Vec<Rule>,
    limits: Limits,
    secrets: Vec<String>,
    hash: [u8; 32],
}
impl Policy {
    pub fn parse(json: &str) -> Result<Policy, String> {
        let t: PolicyText = object(json)?;
        Ok(Policy { rules: rules(t.allow)?, limits: t.limits, secrets: t.secrets, hash: Sha256::digest(json).into() })
    }
}

/// The text of the operator's file, by the rule of [`Operator::load`]. `O_NONBLOCK`: a FIFO is refused at once, not waited for.
fn operator_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let flags = libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    let mut f = std::fs::File::options().read(true).custom_flags(flags).open(path).map_err(|e| match e.raw_os_error() {
        Some(libc::ELOOP) => "a link; name the file itself".to_string(),
        _ => e.to_string(),
    })?;
    let m = f.metadata().map_err(|e| e.to_string())?;
    // SAFETY: a plain query.
    let me = unsafe { libc::geteuid() };
    taken(m.mode(), m.uid(), me)?;
    // A pause for a test (PK_POLICY_PAUSE=PATH): it makes PATH.here when it got here, and goes on when PATH is gone.
    if let Ok(p) = snowglob_flake::switch("PK_POLICY_PAUSE") {
        let _ = std::fs::write(format!("{p}.here"), "");
        while Path::new(&p).exists() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    // The control of that test (PK_POLICY_BYPATH=1): the text is read again by the path, after the check, as before the repair.
    if snowglob_flake::switch("PK_POLICY_BYPATH").is_ok() {
        f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    }
    let mut text = String::new();
    f.take(TEXT_MAX as u64 + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text)
}
/// Whether a file of this mode and owner is taken as the operator's, by a process of user `me`.
fn taken(mode: u32, owner: u32, me: u32) -> Result<(), String> {
    if mode & libc::S_IFMT != libc::S_IFREG {
        return Err("not a plain file".into());
    }
    if owner != 0 && owner != me {
        // A file mounted into a container keeps the owner it has outside.
        return Err(format!(
            "belongs to user {owner}, not to root or to user {me}, who runs this; give it to root where it lies, the mode first: chmod go-w FILE && sudo chown root: FILE"
        ));
    }
    if mode & 0o022 != 0 {
        return Err(format!("its group or anybody else may change it (mode {:o}); use chmod go-w", mode & 0o7777));
    }
    Ok(())
}

/// The operator's file: the most any session of the tenant may do.
#[derive(Debug)]
pub struct Operator {
    max: Policy,
    pub total: Limits,
    pub guard: Guard,
    pub audit: Keep,
    secrets: Vec<Arc<Secret>>,
    hosts: BTreeMap<Name, Vec<IpAddr>>,
    text: String,
}
impl Operator {
    /// The operator's file: a plain file, not reached through a link, of root or of the user who reads it (the server's), that
    /// neither its group nor anybody else may change. It is opened once, and what is read is the file that was looked at.
    pub fn load(path: &Path) -> Result<Operator, String> {
        let s = operator_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Operator::parse(&s).map_err(|e| format!("{}: {e}", path.display()))
    }
    pub fn parse(json: &str) -> Result<Operator, String> {
        Operator::with(json, Secret::load)
    }
    /// The same policy without the keys, for the process that runs guests. It never opens their files.
    pub fn without_keys(json: &str) -> Result<Operator, String> {
        Operator::with(json, |e| Secret::new(e, "not-in-this-process"))
    }
    /// An error if the rules open this port of the host: whoever serves the guests listens there, and an address of the host has many
    /// names.
    pub fn not_on(&self, port: u16) -> Result<(), String> {
        match self.guard.host.iter().find(|h| h.port() == port) {
            Some(h) => Err(format!("permit_host names {h}, where snowglob itself listens: guests never reach that")),
            None => Ok(()),
        }
    }
    /// The file's text. It names the files of the keys, but has no key.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
    fn with(json: &str, load: impl Fn(Entry) -> Result<Secret, String>) -> Result<Operator, String> {
        if json.len() > TEXT_MAX {
            return Err("too long".into());
        }
        let t: OperatorText = object(json)?;
        let nets =
            |v: Vec<String>| v.iter().map(|s| Cidr::parse(s).ok_or(format!("{s:?} is not a network"))).collect::<Result<Vec<_>, _>>();
        let secrets = t.secrets.into_iter().map(|e| load(e).map(Arc::new)).collect::<Result<Vec<_>, _>>()?;
        for (i, s) in secrets.iter().enumerate() {
            if secrets[..i].iter().any(|o| o.name == s.name || o.host == s.host) {
                return Err(format!("secret {}: name or host used twice", s.name));
            }
        }
        let mut hosts = BTreeMap::new();
        for (n, ips) in t.hosts {
            let n = Name::parse(n.as_bytes()).ok_or(format!("hosts: {n:?} is not a host name"))?;
            hosts.insert(n, ips);
        }
        let permit = nets(t.permit_private)?;
        if let Some(c) = permit.iter().find(|c| c.only_this_host()) {
            return Err(format!("permit_private opens other hosts, and {c} is this one: name the address and the port in permit_host"));
        }
        let host = t.permit_host.iter().map(|s| service(s)).collect::<Result<_, _>>()?;
        let limits = t.limits.or(SESSION);
        let max = Policy {
            rules: rules(t.allow)?,
            limits,
            secrets: secrets.iter().map(|s| s.name.clone()).collect(),
            hash: Sha256::digest(json).into(),
        };
        Ok(Operator {
            max,
            total: t.total.or(limits.total()),
            guard: Guard { deny: nets(t.deny)?, permit, host },
            audit: t.audit,
            secrets,
            hosts,
            text: json.into(),
        })
    }
}
/// A service on this host. An address alone would open all that listens there.
fn service(s: &str) -> Result<SocketAddr, String> {
    let a: SocketAddr = s
        .parse()
        .ok()
        .filter(|a: &SocketAddr| a.port() != 0)
        .ok_or(format!("permit_host: {s:?} is not an address with a port, as 10.0.0.5:5000"))?;
    if never(a.ip()) {
        return Err(format!("permit_host: {s}: no configuration opens this address, never"));
    }
    Ok(a)
}

/// How a connection is treated once it is open.
#[derive(Clone, Debug)]
pub enum Mode {
    /// Bytes pass unchecked.
    Plain,
    /// The first bytes must be a ClientHello for the name asked for.
    Tls(Name),
    /// We speak HTTP with both sides and add the key. `clear`: the guest does so without TLS.
    Secret { secret: Arc<Secret>, clear: bool },
}
#[derive(Clone, Debug)]
pub struct Decision {
    pub mode: Mode,
    /// Where to connect; differs from what the guest asked only for `Secret`.
    pub port: u16,
    /// For the audit log.
    pub rule: String,
}

/// What applies to a session: the operator's maximum and every layer above it, all of which must agree.
#[derive(Clone, Debug)]
pub struct Effective {
    op: Arc<Operator>,
    layers: Vec<Arc<Policy>>,
}
impl Effective {
    pub fn new(op: Arc<Operator>, session: Policy) -> Result<Effective, String> {
        Effective { op, layers: Vec::new() }.narrow(session)
    }
    /// For a fork that is allowed less than its parent. Whatever `p` says, it cannot be more.
    pub fn narrow(&self, p: Policy) -> Result<Effective, String> {
        if self.layers.len() >= MAX_LAYERS {
            return Err("too many nested policies".into());
        }
        if let Some(s) = p.secrets.iter().find(|s| !self.all().all(|l| l.secrets.contains(s))) {
            return Err(format!("there is no secret {s:?}"));
        }
        let mut e = self.clone();
        e.layers.push(Arc::new(p));
        Ok(e)
    }
    fn all(&self) -> impl Iterator<Item = &Policy> {
        std::iter::once(&self.op.max).chain(self.layers.iter().map(|l| &**l))
    }
    /// Whether the guest needs our certificate.
    pub fn has_secrets(&self) -> bool {
        self.layers.first().is_some_and(|l| !l.secrets.is_empty())
    }
    pub fn limits(&self) -> Limits {
        self.all().fold(Limits::default(), |a, l| a.min(l.limits))
    }
    /// The secret for `t`, if any session layer uses it. An error if a later layer gave it up: the
    /// host must not become reachable without the secret's restrictions.
    fn secret(&self, t: &Target) -> Result<Option<&Arc<Secret>>, Refused> {
        let Target::Name(n) = t else { return Ok(None) };
        let Some(s) = self.op.secrets.iter().find(|s| s.host == *n) else { return Ok(None) };
        match self.layers.iter().filter(|l| l.secrets.contains(&s.name)).count() {
            0 => Ok(None),
            n if n == self.layers.len() => Ok(Some(s)),
            _ => Err(Refused::NotAllowed),
        }
    }
    /// Addresses the operator's file gives for a name, instead of the host's resolver. They are checked like
    /// any other.
    pub(crate) fn pinned(&self, n: &Name) -> Option<&Vec<IpAddr>> {
        self.op.hosts.get(n)
    }
    /// Whether the guest may know that this name exists.
    pub fn knows(&self, n: &Name) -> bool {
        let t = Target::Name(n.clone());
        match self.secret(&t) {
            Ok(Some(_)) => true,
            Ok(None) => self.all().all(|l| l.rules.iter().any(|r| r.covers(&t))),
            Err(_) => false,
        }
    }
    pub fn decide(&self, t: &Target, port: u16) -> Result<Decision, Refused> {
        if let Some(s) = self.secret(t)? {
            if port != 80 && port != s.port {
                return Err(Refused::NotAllowed);
            }
            return Ok(Decision {
                mode: Mode::Secret { secret: s.clone(), clear: port == 80 },
                port: s.port,
                rule: format!("secret {}", s.name),
            });
        }
        let mut plain = true;
        for l in self.all() {
            let mut hits = l.rules.iter().filter(|r| r.ports.contains(&port) && r.covers(t)).peekable();
            hits.peek().ok_or(Refused::NotAllowed)?;
            plain &= hits.any(|r| r.plain);
        }
        let mode = match t {
            Target::Name(n) if !plain => Mode::Tls(n.clone()),
            _ => Mode::Plain,
        };
        Ok(Decision { rule: format!("{t}:{port}{}", if plain { " plain" } else { "" }), mode, port })
    }
    /// Identifies the policy in the audit log.
    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        self.all().for_each(|l| h.update(l.hash));
        h.finalize()[..8].iter().fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
    }
    pub(crate) fn allows_address(&self, ip: IpAddr, port: u16, own: &[IpAddr]) -> bool {
        self.op.guard.allows(ip, port, own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(s: &str) -> Target {
        Target::Name(Name::parse(s.as_bytes()).unwrap())
    }
    fn ip(s: &str) -> Target {
        Target::Ip(s.parse().unwrap())
    }
    fn op(j: &str) -> Arc<Operator> {
        Arc::new(Operator::parse(j).unwrap())
    }
    fn eff(o: &str, s: &str) -> Effective {
        Effective::new(op(o), Policy::parse(s).unwrap()).unwrap()
    }
    /// 'p' plain, 't' TLS, 's' secret, '-' refused.
    fn how(e: &Effective, t: Target, port: u16) -> char {
        match e.decide(&t, port).map(|d| d.mode) {
            Ok(Mode::Plain) => 'p',
            Ok(Mode::Tls(_)) => 't',
            Ok(Mode::Secret { .. }) => 's',
            Err(_) => '-',
        }
    }

    #[test]
    fn the_operators_file_is_one_that_only_root_or_the_reader_may_change() {
        let file = libc::S_IFREG;
        for (mode, owner, me, ok) in [
            (file | 0o644, 0, 1000, true),
            (file | 0o600, 1000, 1000, true),
            (file | 0o640, 0, 0, true),
            (file | 0o644, 1000, 0, false),
            (file | 0o644, 1001, 1000, false),
            (file | 0o664, 1000, 1000, false),
            (file | 0o646, 0, 1000, false),
            (libc::S_IFIFO | 0o600, 1000, 1000, false),
            (libc::S_IFDIR | 0o700, 1000, 1000, false),
            (libc::S_IFLNK | 0o777, 0, 0, false),
        ] {
            assert_eq!(taken(mode, owner, me).is_ok(), ok, "mode {mode:o} of user {owner}, read by {me}");
        }
    }

    #[test]
    fn nothing_is_allowed_by_default() {
        let all = r#"{"allow":[{"host":"pypi.org"},{"cidr":"0.0.0.0/0","ports":[443]}]}"#;
        for (o, s) in [("{}", "{}"), (all, "{}"), ("{}", all)] {
            let e = eff(o, s);
            assert_eq!((how(&e, name("pypi.org"), 443), how(&e, ip("1.1.1.1"), 443)), ('-', '-'));
            assert!(!e.knows(&Name::parse(b"pypi.org").unwrap()));
        }
    }
    #[test]
    fn exact_name_and_port_only() {
        let e = eff(r#"{"allow":[{"host":"PyPI.org."}]}"#, r#"{"allow":[{"host":"pypi.org"}]}"#);
        assert_eq!(how(&e, name("pypi.org"), 443), 't');
        for (n, p) in [("pypi.org", 80), ("pypi.org", 22), ("upload.pypi.org", 443), ("xpypi.org", 443), ("pypi.org.evil.example", 443)] {
            assert_eq!(how(&e, name(n), p), '-', "{n}:{p}");
        }
        assert_eq!(how(&e, ip("151.101.0.223"), 443), '-', "its address is not its name");
    }
    #[test]
    fn wildcard_is_one_label() {
        let j = r#"{"allow":[{"host":"*.cdn.example"}]}"#;
        let e = eff(j, j);
        assert_eq!(how(&e, name("a.cdn.example"), 443), 't');
        assert_eq!((how(&e, name("cdn.example"), 443), how(&e, name("a.b.cdn.example"), 443)), ('-', '-'));
    }
    #[test]
    fn a_session_can_only_narrow() {
        let e = eff(
            r#"{"allow":[{"host":"a.example","ports":[443,8443]},{"host":"b.example","ports":[80],"plain":true},{"host":"*.c.example"}],"limits":{"conns":5}}"#,
            r#"{"allow":[{"host":"a.example","ports":[443,22],"plain":true},{"host":"b.example","ports":[80]},{"host":"x.c.example"},{"host":"d.example"}],"limits":{"conns":9,"bytes_in":7}}"#,
        );
        assert_eq!(how(&e, name("a.example"), 443), 't', "plain needs both");
        assert_eq!(how(&e, name("b.example"), 80), 't');
        assert_eq!(how(&e, name("x.c.example"), 443), 't');
        for (n, p) in [("a.example", 8443), ("a.example", 22), ("y.c.example", 443), ("d.example", 443)] {
            assert_eq!(how(&e, name(n), p), '-', "{n}:{p}");
        }
        assert_eq!((e.limits().conns, e.limits().bytes_in, e.limits().rate), (Some(5), Some(7), Some(10)));
        let f = e.narrow(Policy::parse(r#"{"allow":[{"host":"a.example"},{"host":"d.example"}]}"#).unwrap()).unwrap();
        assert_eq!((how(&f, name("a.example"), 443), how(&f, name("x.c.example"), 443), how(&f, name("d.example"), 443)), ('t', '-', '-'));
        assert_ne!(e.hash(), f.hash());
    }
    #[test]
    fn literal_addresses_need_a_cidr_rule() {
        let j = r#"{"allow":[{"cidr":"9.9.9.0/24","ports":[5432]},{"host":"pypi.org"}]}"#;
        let e = eff(j, j);
        assert_eq!((how(&e, ip("9.9.9.9"), 5432), how(&e, ip("::ffff:9.9.9.9"), 5432)), ('p', 'p'));
        assert_eq!((how(&e, ip("9.9.9.9"), 443), how(&e, ip("9.9.8.9"), 5432)), ('-', '-'));
    }
    #[test]
    fn refuses_bad_policies() {
        for j in [
            "",
            "[]",
            r#"{"alow":[]}"#,
            r#"{"allow":[{}]}"#,
            r#"{"allow":[{"host":"pypi.org","port":443}]}"#,
            r#"{"allow":[{"host":"*"}]}"#,
            r#"{"allow":[{"host":"*.com"}]}"#,
            r#"{"allow":[{"host":"a.*.com"}]}"#,
            r#"{"allow":[{"host":"*.*.com"}]}"#,
            r#"{"allow":[{"host":"10.0.0.1"}]}"#,
            r#"{"allow":[{"host":"localhost"}]}"#,
            r#"{"allow":[{"host":"https://pypi.org"}]}"#,
            r#"{"allow":[{"host":"pypi.org","ports":[25]}]}"#,
            r#"{"allow":[{"host":"pypi.org","ports":[443,587]}]}"#,
            r#"{"allow":[{"host":"pypi.org","ports":[465]}]}"#,
            r#"{"allow":[{"host":"pypi.org","ports":[0]}]}"#,
            r#"{"allow":[{"host":"pypi.org","ports":[]}]}"#,
            r#"{"allow":[{"host":"pypi.org","ports":[70000]}]}"#,
            r#"{"allow":[{"preset":"everything"}]}"#,
            r#"{"allow":[{"cidr":"10.0.0.1/8"}]}"#,
            r#"{"allow":[{"host":"pypi.org","preset":"npm"}]}"#,
            r#"{"limits":{"conns":-1}}"#,
            r#"{"limits":{"connections":1}}"#,
        ] {
            assert!(Policy::parse(j).is_err(), "session {j}");
            assert!(Operator::parse(j).is_err(), "operator {j}");
        }
        for j in [r#"{"deny":[]}"#, r#"{"permit_private":["10.0.0.0/8"]}"#, r#"{"total":{}}"#, r#"{"secrets":[{"name":"x"}]}"#] {
            assert!(Policy::parse(j).is_err(), "{j} is for operators");
        }
        assert!(Operator::parse(r#"{"permit_private":["ten"]}"#).is_err() && Operator::parse(r#"{"deny":["8.8.8.8"]}"#).is_err());
    }
    #[test]
    fn presets() {
        let j = r#"{"allow":[{"preset":"pypi"},{"preset":"rise"},{"preset":"npm"},{"preset":"github"}]}"#;
        let e = eff(j, j);
        for h in ["pypi.org", "files.pythonhosted.org", "registry.npmjs.org", "github.com", "pypi.riseproject.dev"] {
            assert_eq!(how(&e, name(h), 443), 't', "{h}");
        }
        for h in ["upload.pypi.org", "api.github.com", "gist.github.com"] {
            assert_eq!(how(&e, name(h), 443), '-', "{h}");
        }
    }

    fn with_secret() -> Arc<Operator> {
        let mut o = Operator::parse(r#"{"allow":[{"host":"api.example.com","ports":[443,8443],"plain":true}]}"#).unwrap();
        o.secrets.push(Arc::new(crate::secret::tests::secret("").unwrap()));
        o.max.secrets.push("k".into());
        Arc::new(o)
    }
    #[test]
    fn secrets_are_opt_in_and_replace_the_rule() {
        let host = || name("api.example.com");
        let without = Effective::new(with_secret(), Policy::parse(r#"{"allow":[{"host":"api.example.com"}]}"#).unwrap()).unwrap();
        assert_eq!(how(&without, host(), 443), 't');
        let with = Effective::new(
            with_secret(),
            Policy::parse(r#"{"allow":[{"host":"api.example.com","ports":[443,8443],"plain":true}],"secrets":["k"]}"#).unwrap(),
        )
        .unwrap();
        assert_eq!((how(&with, host(), 443), how(&with, host(), 80), how(&with, host(), 8443)), ('s', 's', '-'));
        assert_eq!(with.decide(&host(), 80).unwrap().port, 443, "never without TLS upstream");
        assert!(with.knows(&Name::parse(b"api.example.com").unwrap()));
        assert!(Effective::new(with_secret(), Policy::parse(r#"{"secrets":["other"]}"#).unwrap()).is_err());
    }
    #[test]
    fn giving_up_a_secret_does_not_open_its_host() {
        let parent =
            Effective::new(with_secret(), Policy::parse(r#"{"allow":[{"host":"api.example.com"}],"secrets":["k"]}"#).unwrap()).unwrap();
        let child = parent.narrow(Policy::parse(r#"{"allow":[{"host":"api.example.com"}]}"#).unwrap()).unwrap();
        assert_eq!(how(&child, name("api.example.com"), 443), '-');
        assert!(!child.knows(&Name::parse(b"api.example.com").unwrap()));
        let plain = Effective::new(with_secret(), Policy::parse("{}").unwrap()).unwrap();
        assert!(plain.narrow(Policy::parse(r#"{"secrets":["k"]}"#).unwrap()).is_err(), "a fork cannot gain one");
    }
}
