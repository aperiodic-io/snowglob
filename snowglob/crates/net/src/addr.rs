//! Which addresses the host may connect to on behalf of a guest.
use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cidr {
    net: IpAddr,
    len: u8,
}
impl Cidr {
    pub fn parse(s: &str) -> Option<Cidr> {
        let (ip, len) = s.split_once('/')?;
        let net: IpAddr = ip.parse().ok()?;
        let max = if net.is_ipv4() { 32 } else { 128 };
        let c = Cidr { net, len: len.parse().ok().filter(|l| *l <= max && !len.starts_with('+'))? };
        // Host bits are a typing error; an IPv4 range written as IPv6 would never match.
        (c.masked(net)? == bits(net) && plain(net) == net).then_some(c)
    }
    /// Nothing in it is another host.
    pub fn only_this_host(&self) -> bool {
        this_host(self.net) && self.len >= 8
    }
    fn masked(&self, ip: IpAddr) -> Option<u128> {
        let width = if self.net.is_ipv4() { 32 } else { 128 };
        (ip.is_ipv4() == self.net.is_ipv4()).then(|| {
            let host = width - self.len as u32;
            bits(ip).checked_shr(host).and_then(|b| b.checked_shl(host)).unwrap_or(0)
        })
    }
    /// `ip` must be in the form [`plain`] returns.
    pub fn contains(&self, ip: IpAddr) -> bool {
        self.masked(ip) == Some(bits(self.net))
    }
}
impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}/{}", self.net, self.len)
    }
}
fn bits(ip: IpAddr) -> u128 {
    match ip {
        IpAddr::V4(a) => u32::from(a) as u128,
        IpAddr::V6(a) => a.into(),
    }
}
/// The IPv4 address inside an IPv4-mapped, SIIT (`::ffff:0:a.b.c.d`), IPv4-compatible (`::a.b.c.d`) or NAT64 one, which is
/// where a packet to it goes; everything else unchanged.
pub fn plain(ip: IpAddr) -> IpAddr {
    let IpAddr::V6(a) = ip else { return ip };
    let (s, low) = (a.segments(), u128::from(a) as u32);
    let siit = s[..6] == [0, 0, 0, 0, 0xffff, 0];
    let compatible = s[..6] == [0; 6] && low > 1;
    if a.to_ipv4_mapped().is_some() || siit || compatible || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return Ipv4Addr::from(low).into();
    }
    ip
}
/// The IPv4 address that an IPv6 one carries to a tunnel of this host or to a relay, which sends it on there: 6to4
/// (`2002:WWXX:YYZZ::/48`), ISATAP (an interface `::5efe:a.b.c.d` or `::200:5efe:a.b.c.d` under any prefix) and the client of
/// Teredo (`2001::/32`, its address turned round). Such an address is two: what it is, and where it may end.
fn carried(ip: IpAddr) -> Option<Ipv4Addr> {
    let IpAddr::V6(a) = ip else { return None };
    let (s, low) = (a.segments(), u128::from(a) as u32);
    match s {
        [0x2002, hi, lo, ..] => Some(Ipv4Addr::from((hi as u32) << 16 | lo as u32)),
        [0x2001, 0, ..] => Some(Ipv4Addr::from(!low)),
        [.., u, 0x5efe, _, _] if u & 0xfcff == 0 => Some(Ipv4Addr::from(low)),
        _ => None,
    }
}

const fn v4(a: u8, b: u8, c: u8, d: u8, len: u8) -> Cidr {
    Cidr { net: IpAddr::V4(Ipv4Addr::new(a, b, c, d)), len }
}
const fn v6(s: [u16; 8], len: u8) -> Cidr {
    Cidr { net: IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7])), len }
}
/// No configuration opens these.
const NEVER: &[Cidr] = &[
    v4(0, 0, 0, 0, 8),
    v4(169, 254, 0, 0, 16),
    v4(224, 0, 0, 0, 3),
    v4(100, 100, 100, 200, 32),
    v4(168, 63, 129, 16, 32),
    v4(192, 0, 0, 192, 32),
    v6([0; 8], 128),
    v6([0xfe80, 0, 0, 0, 0, 0, 0, 0], 10),
    v6([0xff00, 0, 0, 0, 0, 0, 0, 0], 8),
    v6([0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254], 128),
    // The NAT64 prefix for local use (RFC 8215): a translator of this network takes it to any IPv4 address, the metadata service's
    // too, and where in the address that one is depends on the length of the prefix it was given (RFC 6052), which we don't know.
    v6([0x64, 0xff9b, 1, 0, 0, 0, 0, 0], 48),
];
const PRIVATE: &[Cidr] = &[
    v4(10, 0, 0, 0, 8),
    v4(100, 64, 0, 0, 10),
    v4(127, 0, 0, 0, 8),
    v4(172, 16, 0, 0, 12),
    v4(192, 0, 0, 0, 24),
    v4(192, 0, 2, 0, 24),
    v4(192, 88, 99, 0, 24),
    v4(192, 168, 0, 0, 16),
    v4(198, 18, 0, 0, 15),
    v4(198, 51, 100, 0, 24),
    v4(203, 0, 113, 0, 24),
    v6([0x2001, 0, 0, 0, 0, 0, 0, 0], 23),
    v6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 0], 32),
    v6([0x2002, 0, 0, 0, 0, 0, 0, 0], 16),
    v6([0x3fff, 0, 0, 0, 0, 0, 0, 0], 20),
];
const GLOBAL_V6: Cidr = v6([0x2000, 0, 0, 0, 0, 0, 0, 0], 3);

/// Loopback, all of it, whether or not an interface has the address.
fn this_host(ip: IpAddr) -> bool {
    plain(ip).is_loopback()
}

/// Whether no configuration opens it, nor what it carries to a tunnel.
pub fn never(ip: IpAddr) -> bool {
    let ip = plain(ip);
    NEVER.iter().any(|c| c.contains(ip)) || carried(ip).is_some_and(|v4| never(v4.into()))
}

/// Decides about addresses. Used on every address right before connecting to it.
#[derive(Clone, Debug, Default)]
pub struct Guard {
    /// Refused always, whatever else is said.
    pub deny: Vec<Cidr>,
    /// Private ranges the operator opened. They hold for other hosts only: whoever opens a network doesn't think of what listens here.
    pub permit: Vec<Cidr>,
    /// Services of this host that the operator opened, one by one.
    pub host: Vec<SocketAddr>,
}
impl Guard {
    /// `own` are the addresses of this host, from [`own_addresses`].
    pub fn allows(&self, ip: IpAddr, port: u16, own: &[IpAddr]) -> bool {
        let ip = plain(ip);
        let any = |l: &[Cidr]| l.iter().any(|c| c.contains(ip));
        if never(ip) || any(&self.deny) {
            return false;
        }
        // Where a tunnel takes it must be open too, as another host: services of this one are opened by their own address.
        if let Some(v4) = carried(ip) {
            let here = this_host(v4.into()) || own.iter().any(|o| plain(*o) == IpAddr::V4(v4));
            if here || !self.allows(v4.into(), port, own) {
                return false;
            }
        }
        if this_host(ip) || own.iter().any(|o| plain(*o) == ip) {
            return self.host.iter().any(|h| plain(h.ip()) == ip && h.port() == port);
        }
        any(&self.permit) || !(any(PRIVATE) || (ip.is_ipv6() && !GLOBAL_V6.contains(ip)))
    }
}

/// Addresses of all interfaces of this host at this moment.
pub fn own_addresses() -> io::Result<Vec<IpAddr>> {
    let mut v = Vec::new();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: the list is only read between getifaddrs and freeifaddrs, and each address is read as
    // the type its family says.
    unsafe {
        if libc::getifaddrs(&mut head) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut p = head;
        while let Some(i) = p.as_ref() {
            p = i.ifa_next;
            match i.ifa_addr.as_ref().map(|a| a.sa_family as i32) {
                Some(libc::AF_INET) => {
                    let a = i.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                    v.push(Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr)).into());
                }
                Some(libc::AF_INET6) => {
                    let a = i.ifa_addr.cast::<libc::sockaddr_in6>().read_unaligned();
                    v.push(Ipv6Addr::from(a.sin6_addr.s6_addr).into());
                }
                _ => {}
            }
        }
        libc::freeifaddrs(head);
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    fn guard(permit: &[&str], deny: &[&str]) -> Guard {
        let l = |v: &[&str]| v.iter().map(|s| Cidr::parse(s).unwrap()).collect();
        Guard { permit: l(permit), deny: l(deny), host: vec![] }
    }

    /// First and last address of every blocked range, and their neighbours outside.
    #[test]
    fn edges_of_every_range() {
        let g = Guard::default();
        for (first, last) in [
            ("0.0.0.0", "0.255.255.255"),
            ("10.0.0.0", "10.255.255.255"),
            ("100.64.0.0", "100.127.255.255"),
            ("127.0.0.0", "127.255.255.255"),
            ("169.254.0.0", "169.254.255.255"),
            ("172.16.0.0", "172.31.255.255"),
            ("192.0.0.0", "192.0.0.255"),
            ("192.0.2.0", "192.0.2.255"),
            ("192.88.99.0", "192.88.99.255"),
            ("192.168.0.0", "192.168.255.255"),
            ("198.18.0.0", "198.19.255.255"),
            ("198.51.100.0", "198.51.100.255"),
            ("203.0.113.0", "203.0.113.255"),
            ("224.0.0.0", "255.255.255.255"),
            ("168.63.129.16", "168.63.129.16"),
        ] {
            let (a, b) = (u32::from(first.parse::<Ipv4Addr>().unwrap()), u32::from(last.parse::<Ipv4Addr>().unwrap()));
            for blocked in [a, b, a + (b - a) / 2] {
                let v4 = Ipv4Addr::from(blocked);
                assert!(!g.allows(v4.into(), 80, &[]), "{v4}");
                assert!(!g.allows(v4.to_ipv6_mapped().into(), 80, &[]), "mapped {v4}");
                assert!(!g.allows(ip(&format!("64:ff9b::{v4}")), 80, &[]), "nat64 {v4}");
            }
            for open in [a.checked_sub(1), b.checked_add(1)].into_iter().flatten() {
                assert!(g.allows(Ipv4Addr::from(open).into(), 80, &[]), "{}", Ipv4Addr::from(open));
            }
        }
    }
    #[test]
    fn ipv6() {
        let g = Guard::default();
        for s in [
            "::",
            "::1",
            "::7f00:1",
            "::ffff:0:127.0.0.1",
            "64:ff9b:1::a00:1",
            "100::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "febf::1",
            "fec0::1",
            "ff02::1",
            "2001::1",
            "2001:1ff::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff:fff::1",
            "4000::1",
            "5f00::1",
            "fd00:ec2::254",
            // An address of the internet that a tunnel of this host takes to a private one.
            "2606:4700::5efe:10.0.0.1",
            "2a00:1450::200:5efe:192.168.1.1",
        ] {
            assert!(!g.allows(ip(s), 80, &[]), "{s}");
        }
        for s in [
            "2606:4700::5efe:8.8.8.8",
            "2606:4700::1111",
            "2a00:1450:4001::200e",
            "2001:200::1",
            "2001:4860:4860::8888",
            "64:ff9b::8.8.8.8",
        ] {
            assert!(g.allows(ip(s), 80, &[]), "{s}");
        }
    }
    #[test]
    fn metadata_cannot_be_permitted() {
        let g = guard(&["0.0.0.0/0", "::/0"], &[]);
        for s in [
            "169.254.169.254",
            "169.254.170.2",
            "100.100.100.200",
            "168.63.129.16",
            "192.0.0.192",
            "fd00:ec2::254",
            "fe80::1",
            "0.0.0.0",
            "::",
            "::ffff:169.254.169.254",
            "64:ff9b::169.254.169.254",
            // The same in the forms that carry it to a tunnel of this host or a relay: SIIT, IPv4-compatible, 6to4, ISATAP under a
            // prefix of the internet, Teredo's client (its address turned round).
            "::ffff:0:169.254.169.254",
            "::169.254.169.254",
            "2002:a9fe:a9fe::1",
            "2606:4700::5efe:169.254.169.254",
            "2001:4860::200:5efe:a9fe:a9fe",
            "2001:0:102:304::5601:5601",
            // The NAT64 prefix for local use (RFC 8215), which a translator of this network takes to IPv4 as it does 64:ff9b::/96.
            "64:ff9b:1::a9fe:a9fe",
        ] {
            assert!(!g.allows(ip(s), 80, &[]), "{s}");
        }
        assert!(g.allows(ip("10.1.2.3"), 80, &[]) && g.allows(ip("fd12::1"), 80, &[]));
    }
    #[test]
    fn permit_opens_only_its_range() {
        let g = guard(&["10.1.2.0/24"], &[]);
        assert!(g.allows(ip("10.1.2.255"), 80, &[]) && g.allows(ip("::ffff:10.1.2.3"), 80, &[]));
        assert!(!g.allows(ip("10.1.3.0"), 80, &[]) && !g.allows(ip("127.0.0.1"), 80, &[]));
    }
    #[test]
    fn no_range_opens_this_host() {
        let own = [ip("10.1.2.3"), ip("fd12::1"), ip("93.184.216.34")];
        let mut g = guard(&["0.0.0.0/0", "::/0", "10.1.2.3/32", "127.0.0.0/8"], &[]);
        let ours = [
            "10.1.2.3",
            "::ffff:10.1.2.3",
            "::ffff:0:10.1.2.3",
            "64:ff9b::10.1.2.3",
            "fd12::1",
            "93.184.216.34",
            "127.0.0.1",
            "127.9.9.9",
            "::1",
        ];
        // Nor by a tunnel: no form that carries it to one opens this host, whatever is permitted of IPv6.
        let tunnelled = ["2002:7f00:1::1", "2002:a01:203::", "2606:4700::5efe:127.0.0.1", "2606:4700::5efe:10.1.2.3"];
        for s in tunnelled {
            assert!(!g.allows(ip(s), 80, &own), "{s}");
        }
        for s in ours {
            assert!(!g.allows(ip(s), 80, &own), "{s}");
        }
        assert!(g.allows(ip("10.1.2.4"), 80, &own) && g.allows(ip("fd12::2"), 80, &own));
        // One by one they can be opened, and nothing next to them.
        g.host = ["10.1.2.3:80", "127.0.0.1:80", "169.254.169.254:80"].map(|a| a.parse().unwrap()).into();
        assert!(!g.allows(ip("10.1.2.3"), 81, &own) && !Guard::allows(&g, ip("127.0.0.1"), 81, &own));
        for s in ours {
            assert_eq!(g.allows(ip(s), 80, &own), s.contains("10.1.2.3") || s == "127.0.0.1", "{s}");
        }
        // Services of this host are opened by their address, not by one that a tunnel takes there.
        for s in tunnelled {
            assert!(!g.allows(ip(s), 80, &own), "{s}");
        }
        assert!(!g.allows(ip("169.254.169.254"), 80, &own));
        // It says nothing about an address that belongs to another host.
        g.permit.clear();
        assert!(!g.allows(ip("10.1.2.3"), 80, &[]));
    }
    #[test]
    fn deny_wins() {
        let g = guard(&["10.0.0.0/8"], &["10.1.0.0/16", "8.8.8.8/32", "2606:4700::/32"]);
        for s in ["10.1.0.1", "8.8.8.8", "::ffff:8.8.8.8", "2606:4700::1", "2a00:1450::5efe:8.8.8.8", "2002:808:808::1"] {
            assert!(!g.allows(ip(s), 80, &[]), "{s}");
        }
        assert!(g.allows(ip("10.2.0.1"), 80, &[]) && g.allows(ip("8.8.4.4"), 80, &[]));
    }
    #[test]
    fn own_addresses_are_blocked() {
        let own = [ip("93.184.216.34"), ip("2606:2800::1")];
        let g = Guard::default();
        assert!(!g.allows(own[0], 80, &own) && !g.allows(own[1], 80, &own) && !g.allows(ip("::ffff:93.184.216.34"), 80, &own));
        assert!(g.allows(own[0], 80, &[]));
        assert!(own_addresses().unwrap().contains(&ip("127.0.0.1")));
    }
    #[test]
    fn cidr_syntax() {
        for s in [
            "10.0.0.0",
            "10.0.0.1/8",
            "10.0.0.0/33",
            "10.0.0.0/+8",
            "10.0.0.0/-1",
            "::/129",
            "::ffff:10.0.0.0/104",
            "a/8",
            "/8",
            "10.0.0.0/8/8",
        ] {
            assert_eq!(Cidr::parse(s), None, "{s}");
        }
        assert!(Cidr::parse("0.0.0.0/0").unwrap().contains(ip("1.2.3.4")));
        assert!(!Cidr::parse("0.0.0.0/0").unwrap().contains(ip("::1")));
        assert!(Cidr::parse("::/0").unwrap().contains(ip("::1")));
    }
}
