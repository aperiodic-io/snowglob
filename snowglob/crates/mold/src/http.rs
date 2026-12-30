//! HTTP with the network policy applied: every hop is checked, redirects are followed by hand and
//! never carry credentials to another origin.
use crate::error::{Error, Result};
use crate::reference::clip;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};
use ureq::http::{header, Uri};
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Proxy};

pub(crate) type Response = ureq::http::Response<ureq::Body>;

const MAX_REDIRECTS: usize = 5;

/// Which network endpoints a pull may talk to.
#[derive(Clone, Debug, Default)]
pub struct NetPolicy {
    /// If set, only these registries (`docker.io`, `ghcr.io`, `host:port`, ...) may be used. Token
    /// and blob-storage hosts named by an allowed registry are not matched against this list.
    pub registries: Option<Vec<String>>,
    /// Permit loopback, private, link-local and other non-public addresses, and those of this host, wherever the pull goes.
    pub allow_private: bool,
    /// The hosts (`host[:port]`, as images name them) that may be at such an address: those the operator listed. Not the places they
    /// send a pull to, their blobs or their token servers, unless those are listed too: they are judged as any other.
    pub private_origins: Vec<String>,
    /// The operator's HTTPS proxy refuses such addresses by itself. Without that, a name that only the proxy can look up is
    /// refused, unless it comes from a registry that is well known, the mirror, or on the list above.
    pub proxy_guards: bool,
    /// Talk plain HTTP to the registry. Credentials are then sent in clear text.
    pub plain_http: bool,
    /// Host (and port) that serves copies of Docker Hub's images, asked instead of Docker Hub. It
    /// decides which image a tag means, so it is trusted as Docker Hub is. Pulls with credentials
    /// do not go there.
    pub docker_mirror: Option<String>,
    /// The certificates that TLS trusts, each in DER. `None`: those this process reads ([`operator_roots`]). An image helper
    /// starts with no environment and may read no file of the host, so the server gives it its own (`remote::Job`).
    pub roots: Option<std::sync::Arc<Vec<Vec<u8>>>>,
}

/// The certificates that the operator trusts: SSL_CERT_FILE and SSL_CERT_DIR if set, else the system's store, read once for
/// the whole process. A server reads them before its walls go up; empty if none could be read.
pub fn operator_roots() -> std::sync::Arc<Vec<Vec<u8>>> {
    static ROOTS: std::sync::OnceLock<std::sync::Arc<Vec<Vec<u8>>>> = std::sync::OnceLock::new();
    ROOTS
        .get_or_init(|| std::sync::Arc::new(rustls_native_certs::load_native_certs().certs.iter().map(|c| c.as_ref().to_vec()).collect()))
        .clone()
}

pub(crate) struct Http {
    direct: Agent,
    proxied: Option<(Agent, Proxy)>,
    allow_private: bool,
    origins: Vec<(String, u16)>,
    /// Names that cannot be looked up here may go to the proxy.
    unseen: bool,
    plain_http: bool,
    pub deadline: Option<Instant>,
}

/// Resolver that drops non-public addresses, so the address checked is the address connected to.
#[derive(Debug)]
struct Guard {
    inner: DefaultResolver,
    allow_private: bool,
    /// The hosts and ports that may be private.
    origins: Vec<(String, u16)>,
}
/// The host and port of a registry as images name it (`host[:port]`), for `scheme`.
fn origin_of(registry: &str, plain_http: bool) -> Option<(String, u16)> {
    let u = parse(&format!("{}://{registry}/", if plain_http { "http" } else { "https" })).ok()?;
    let (_, host, port) = origin(&u);
    Some((host, port))
}
/// Whether `u` goes to one of those hosts and ports.
fn is_origin(o: &[(String, u16)], u: &Uri) -> bool {
    let (_, host, port) = origin(u);
    o.iter().any(|(h, p)| (h, *p) == (&host, port))
}

impl Resolver for Guard {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let all = self.inner.resolve(uri, config, timeout)?;
        let mut ok = self.empty();
        let here = self.allow_private || is_origin(&self.origins, uri);
        for a in all.iter() {
            if here || may_reach(a.ip()) {
                ok.push(*a);
            }
        }
        if ok.is_empty() {
            return Err(ureq::Error::Io(std::io::Error::new(std::io::ErrorKind::PermissionDenied, PrivateAddress)));
        }
        Ok(ok)
    }
}

#[derive(Debug)]
struct PrivateAddress;
impl std::fmt::Display for PrivateAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("host resolves to a private address or to this host")
    }
}
impl std::error::Error for PrivateAddress {}

fn roots(policy: &NetPolicy) -> RootCerts {
    let found = policy.roots.clone().unwrap_or_else(operator_roots);
    if found.is_empty() {
        return RootCerts::WebPki;
    }
    let v: Vec<_> = found.iter().map(|c| Certificate::from_der(c).to_owned()).collect();
    RootCerts::from(v)
}

impl Http {
    /// `known`: the registry is one whose redirects and token servers can be trusted to be no trap.
    pub fn new(policy: &NetPolicy, timeout: Option<Duration>, known: bool) -> Http {
        let tls = TlsConfig::builder().root_certs(roots(policy)).build();
        let origins: Vec<_> = policy.private_origins.iter().filter_map(|r| origin_of(r, policy.plain_http)).collect();
        let agent = |proxy: Option<Proxy>, guard: bool| {
            let cfg = Agent::config_builder()
                .proxy(proxy)
                .tls_config(tls.clone())
                .max_redirects(0)
                .max_redirects_will_error(false)
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_recv_response(Some(Duration::from_secs(60)))
                .timeout_per_read(Some(Duration::from_secs(60)))
                .user_agent("snowglob-oci/0.1")
                .build();
            let inner = DefaultResolver::default();
            let (allow_private, origins) = (policy.allow_private || !guard, origins.clone());
            Agent::with_parts(cfg, DefaultConnector::default(), Guard { inner, allow_private, origins })
        };
        Http {
            direct: agent(None, true),
            // The unguarded resolver here only ever looks up the operator's own proxy.
            proxied: Proxy::try_from_env().map(|p| (agent(Some(p.clone()), false), p)),
            allow_private: policy.allow_private,
            origins,
            unseen: known || policy.proxy_guards,
            plain_http: policy.plain_http,
            deadline: timeout.map(|t| Instant::now() + t),
        }
    }

    /// GET `url`, following redirects. The caller interprets the status. Also says whether a redirect left the origin
    /// (scheme, host, port) of `url`: then the answer is not that origin's word.
    pub fn get(&self, url: &str, accept: &[&str], auth: Option<&str>) -> Result<(Response, bool)> {
        let mut uri = parse(url)?;
        let (mut auth, mut left) = (auth, false);
        for _ in 0..=MAX_REDIRECTS {
            let agent = self.agent_for(&uri)?;
            let mut req = agent.get(uri.clone());
            if !accept.is_empty() {
                req = req.header(header::ACCEPT, accept.join(", "));
            }
            if let Some(a) = auth {
                req = req.header(header::AUTHORIZATION, a);
            }
            let time = self.remaining()?;
            let resp = req.config().timeout_global(time).build().call().map_err(|e| transport(&uri, e))?;
            if !matches!(resp.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok((resp, left));
            }
            let loc = resp.headers().get(header::LOCATION).and_then(|v| v.to_str().ok());
            let next = join(&uri, loc.ok_or_else(|| Error::Protocol("redirect without location".into()))?)?;
            if uri.scheme_str() == Some("https") && next.scheme_str() != Some("https") {
                return Err(Error::Policy(format!("redirect from https to {}", show(&next))));
            }
            recycle(resp);
            if origin(&uri) != origin(&next) {
                (auth, left) = (None, true);
            }
            uri = next;
        }
        Err(Error::Protocol("too many redirects".into()))
    }

    pub fn remaining(&self) -> Result<Option<Duration>> {
        match self.deadline {
            None => Ok(None),
            Some(d) => match d.checked_duration_since(Instant::now()) {
                Some(l) if !l.is_zero() => Ok(Some(l)),
                _ => Err(Error::Transport("pull timed out".into())),
            },
        }
    }

    fn agent_for(&self, uri: &Uri) -> Result<&Agent> {
        let https = match uri.scheme_str() {
            Some("https") => true,
            Some("http") if self.plain_http => false,
            _ => return Err(Error::Policy(format!("plain HTTP to {}", show(uri)))),
        };
        // Only HTTPS is proxied (by CONNECT): plain HTTP is for explicitly configured local registries.
        let Some((agent, _)) = self.proxied.as_ref().filter(|(_, p)| https && !p.is_no_proxy(uri)) else {
            return Ok(&self.direct);
        };
        if !self.allow_private && !is_origin(&self.origins, uri) {
            check_for_proxy(uri.host().unwrap_or("").trim_matches(['[', ']']), self.unseen)?;
        }
        Ok(agent)
    }
}

/// The proxy looks the name up itself and has the last word (it may get another answer than we do); refuse what we can see.
/// No answer is normal behind a proxy, but then nobody has checked the name: `unseen` says whether that will do.
fn check_for_proxy(host: &str, unseen: bool) -> Result<()> {
    match (host, 443u16).to_socket_addrs() {
        Ok(a) if a.clone().any(|a| !may_reach(a.ip())) => {
            Err(Error::Policy(format!("{host} resolves to a private address or to this host")))
        }
        Err(_) if !unseen => Err(Error::Policy(format!(
            "{host} cannot be looked up here, only by the proxy, so nobody checks that it is no private address. \
             SNOWGLOB_PROXY_GUARDS=1 says that the proxy refuses those itself"
        ))),
        _ => Ok(()),
    }
}

/// Read the rest of a small body so that its connection can be used again.
pub(crate) fn recycle(resp: Response) {
    let _ = std::io::copy(&mut resp.into_body().into_reader().take(64 << 10), &mut std::io::sink());
}

fn parse(url: &str) -> Result<Uri> {
    let bad = || Error::Protocol(format!("bad URL {:?}", clip(url.split('?').next().unwrap_or(""))));
    let u: Uri = url.parse().map_err(|_| bad())?;
    let a = u.authority().ok_or_else(bad)?;
    if a.as_str().contains('@') || a.host().is_empty() || !matches!(u.scheme_str(), Some("http" | "https")) {
        return Err(bad());
    }
    Ok(u)
}

fn origin(u: &Uri) -> (Option<&str>, String, u16) {
    let port = u.port_u16().unwrap_or(if u.scheme_str() == Some("http") { 80 } else { 443 });
    (u.scheme_str(), u.host().unwrap_or("").to_ascii_lowercase(), port)
}

fn join(base: &Uri, loc: &str) -> Result<Uri> {
    let loc = loc.split('#').next().unwrap_or("");
    let scheme = base.scheme_str().unwrap_or("https");
    let auth = base.authority().map_or("", |a| a.as_str());
    if loc.contains("://") && !loc.starts_with('/') {
        parse(loc)
    } else if loc.starts_with("//") {
        parse(&format!("{scheme}:{loc}"))
    } else if loc.starts_with('/') {
        parse(&format!("{scheme}://{auth}{loc}"))
    } else {
        let dir = base.path().rsplit_once('/').map_or("", |p| p.0);
        parse(&format!("{scheme}://{auth}{dir}/{loc}"))
    }
}

/// URL without its query, which can hold signatures.
pub(crate) fn show(u: &Uri) -> String {
    format!("{}://{}{}", u.scheme_str().unwrap_or(""), u.host().unwrap_or(""), clip(u.path()))
}

fn transport(uri: &Uri, e: ureq::Error) -> Error {
    if let ureq::Error::Io(io) = &e {
        if io.get_ref().is_some_and(|x| x.is::<PrivateAddress>()) {
            return Error::Policy(format!("{} resolves to a private address or to this host", uri.host().unwrap_or("")));
        }
    }
    Error::Transport(format!("{}: {e}", uri.host().unwrap_or("")))
}

fn may_reach(ip: IpAddr) -> bool {
    reach(ip, is_own)
}
fn reach(ip: IpAddr, own: impl Fn(IpAddr) -> bool) -> bool {
    let inside = if let IpAddr::V6(a) = ip { inside(a) } else { None };
    is_public(ip) && !own(ip) && !inside.is_some_and(|a| own(a.into()))
}

/// Whether `ip` belongs to this host, public or not: what listens there may take a connection from here for a trusted one.
/// The kernel is asked: it binds a socket only to its own addresses. Nothing is sent. A public address that a router in
/// front translates to this host is not found out.
fn is_own(ip: IpAddr) -> bool {
    // Where `ip_nonlocal_bind` is set, every address can be bound, one from the documentation too. Then the way there tells:
    // from itself leads only to one of our own (though a second address on an interface may be missed).
    let nobody: IpAddr =
        if ip.is_ipv4() { Ipv4Addr::new(192, 0, 2, 1).into() } else { Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into() };
    match UdpSocket::bind((ip, 0)) {
        Ok(s) if UdpSocket::bind((nobody, 0)).is_ok() => {
            drop(s);
            let any: IpAddr = if ip.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
            let from = UdpSocket::bind((any, 0)).and_then(|s| s.connect((ip, 9)).and_then(|()| s.local_addr()));
            from.is_ok_and(|a| a.ip() == ip)
        }
        Ok(_) => true,
        // Not ours, or no such protocol here. Anything else is no answer, and so a refusal.
        Err(e) => !matches!(e.raw_os_error(), Some(EADDRNOTAVAIL | EAFNOSUPPORT)),
    }
}
const EAFNOSUPPORT: i32 = 97;
const EADDRNOTAVAIL: i32 = 99;

/// Whether `ip` is globally routable unicast.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public4(a),
        IpAddr::V6(a) => public6(a),
    }
}

fn public4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(o[0] == 0
        || a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_documentation()
        || o[0] == 100 && o[1] & 0xc0 == 64 // carrier NAT, also used for cloud metadata
        || o[..3] == [192, 0, 0]
        || o[..3] == [192, 88, 99]
        || o == [168, 63, 129, 16] // public by its number, but on Azure the host's own services
        || o[0] == 198 && o[1] & 0xfe == 18
        || o[0] >= 224)
}

/// The IPv4 address that a packet for this one ends at, if it names one.
fn inside(a: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = a.segments();
    let v4 = |hi: u16, lo: u16| Some(Ipv4Addr::from(((hi as u32) << 16) | lo as u32));
    match s {
        [0, 0, 0, 0, 0, 0xffff, hi, lo] => v4(hi, lo),         // mapped
        [0x64, 0xff9b, 0, 0, 0, 0, hi, lo] => v4(hi, lo),      // NAT64
        [0x2002, hi, lo, ..] => v4(hi, lo),                    // 6to4
        [_, _, _, _, 0 | 0x200, 0x5efe, hi, lo] => v4(hi, lo), // ISATAP
        _ => None,
    }
}
fn public6(a: Ipv6Addr) -> bool {
    let s = a.segments();
    if inside(a).is_some_and(|a| !public4(a)) {
        return false;
    }
    // Those that only wrap one, in blocks which aren't global unicast.
    if s[..6] == [0, 0, 0, 0, 0, 0xffff] || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return true;
    }
    // Global unicast is 2000::/3, minus Teredo and other special blocks in 2001::/23 and documentation.
    s[0] & 0xe000 == 0x2000 && !(s[0] == 0x2001 && (s[1] < 0x200 || s[1] == 0xdb8)) && s[0] != 0x3fff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_classes() {
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.100.200",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "fe80::1",
            "168.63.129.16",
            "::ffff:168.63.129.16",
            "64:ff9b::a83f:8110",
            "2002:a83f:8110::",
            "2001:470:1::5efe:10.0.0.1",
            "2001:470:1:0:200:5efe:a83f:8110",
            "64:ff9b:1::7f00:1",
            "fc00::1",
            "fd00:ec2::254",
            "ff02::1",
            "2001:db8::1",
            "2001::1",
            "::127.0.0.1",
        ] {
            assert!(!is_public(a.parse().unwrap()), "{a}");
        }
        for a in ["1.1.1.1", "54.165.248.33", "172.32.0.1", "2606:4700::1111", "::ffff:1.1.1.1", "2001:4860:4860::8888"] {
            assert!(is_public(a.parse().unwrap()), "{a}");
        }
    }

    #[test]
    fn own_addresses() {
        // 127.0.0.2 is on no list of interfaces, and still it is this host.
        assert!(is_own("127.0.0.1".parse().unwrap()));
        assert!(is_own("127.0.0.2".parse().unwrap()) || std::fs::read("/proc/sys/net/ipv4/ip_nonlocal_bind").is_ok_and(|v| v != b"0\n"));
        for a in ["1.1.1.1", "2606:4700::1111"] {
            assert!(!is_own(a.parse().unwrap()), "{a}");
        }
        // Set by hand for a run in a network namespace of its own, where this host has a public address.
        for a in std::env::var("OWN").unwrap_or_default().split_whitespace() {
            assert!(is_public(a.parse().unwrap()) && !may_reach(a.parse().unwrap()), "{a}");
        }
    }

    /// A public address of this host is not reached: `own_addresses` again, in a network namespace of its own where 8.7.6.5 is on lo:0
    /// (a review: nothing else asked `may_reach` for an address of this host, and with it always true no test failed). As root only.
    #[test]
    fn a_public_address_of_this_host_is_not_reached() {
        // SIOCSIFFLAGS up on lo, SIOCSIFADDR 8.7.6.5 on lo:0.
        const LO: &str = "import socket,fcntl,struct\ns=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)\n\
            fcntl.ioctl(s,0x8914,struct.pack('16sh14x',b'lo',0x49))\n\
            fcntl.ioctl(s,0x8916,struct.pack('16sH2s4s8x',b'lo:0',socket.AF_INET,b'\\0\\0',socket.inet_aton('8.7.6.5')))\n";
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let uid = status.lines().find_map(|l| l.strip_prefix("Uid:")).and_then(|l| l.split_whitespace().nth(1));
        if uid != Some("0") {
            return crate::not_run::not_run("needs root for a network namespace of its own");
        }
        let exe = std::env::current_exe().unwrap();
        let script = format!("python3 -I -c \"$LO\" && OWN=8.7.6.5 '{}' --exact http::tests::own_addresses", exe.display());
        let out = std::process::Command::new("unshare").args(["-n", "sh", "-c", &script]).env("LO", LO).output();
        let Ok(out) = out else { return crate::not_run::not_run("unshare is missing") };
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
    }
    /// A public address of this host, by itself and wrapped into others that lead to it. The host knows only the first as its own.
    #[test]
    fn our_own_address_inside_another() {
        for (a, ours) in
            ["8.7.6.5", "::ffff:8.7.6.5", "64:ff9b::8.7.6.5", "2002:807:605::1", "2a00:1::5efe:8.7.6.5", "2a00:1::200:5efe:8.7.6.5"]
                .map(|a| (a, true))
                .into_iter()
                .chain(["8.7.6.4", "64:ff9b::8.7.6.4", "2002:807:604::1", "2a00:1::807:605"].map(|a| (a, false)))
        {
            assert_eq!(reach(a.parse().unwrap(), |a| a == IpAddr::from([8, 7, 6, 5])), !ours, "{a}");
        }
    }

    #[test]
    fn names_that_only_the_proxy_can_look_up() {
        assert!(check_for_proxy("registry.invalid", true).is_ok());
        assert!(matches!(check_for_proxy("registry.invalid", false), Err(Error::Policy(_))));
        for seen in ["localhost", "127.0.0.1", "169.254.169.254", "168.63.129.16", "::ffff:10.0.0.1"] {
            assert!(matches!(check_for_proxy(seen, true), Err(Error::Policy(_))), "{seen}");
        }
        assert!(check_for_proxy("1.1.1.1", false).is_ok());
    }

    #[test]
    fn redirect_targets() {
        let b = parse("https://h.x:8443/a/b?q=1").unwrap();
        let j = |l| join(&b, l).map(|u| u.to_string());
        assert_eq!(j("/z?s=http://q").unwrap(), "https://h.x:8443/z?s=http://q");
        assert_eq!(j("z").unwrap(), "https://h.x:8443/a/z");
        assert_eq!(j("//o.x/z").unwrap(), "https://o.x/z");
        assert_eq!(j("http://o.x/z").unwrap(), "http://o.x/z");
        for l in ["ftp://o.x/", "file:///etc/passwd", "https://u:p@o.x/", "https:///x"] {
            assert!(j(l).is_err(), "{l}");
        }
        assert_eq!(origin(&parse("https://A.x/").unwrap()), origin(&parse("https://a.x:443/q").unwrap()));
    }
}
