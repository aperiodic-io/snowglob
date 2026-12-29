//! The guest's DNS server: a pure function of the policy and of a table that belongs to the machine.
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use crate::addr::plain;
use crate::Name;

/// Where the guest finds its DNS server (port 53, UDP). `/etc/resolv.conf` must say so.
pub const RESOLVER: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 3);
/// 198.18.0.0/15 is for benchmarks and never on the Internet.
const BASE: u32 = u32::from_be_bytes([198, 18, 0, 0]);
const MAX_NAMES: usize = 4096;
const TTL: u32 = 60;

/// Made-up addresses handed to a guest, each standing for one name.
///
/// This is machine state: clone it with the machine (O(1)), restore it on rewind, and store it with
/// checkpoints. The answers it gives are inputs of the machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names(Arc<Vec<Name>>);

/// What a guest means by an address it connects to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Name(Name),
    Ip(IpAddr),
}
impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Target::Name(n) => n.fmt(f),
            Target::Ip(a) => a.fmt(f),
        }
    }
}

/// An answer, and the name that was asked for if the policy does not know it (for the audit log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub packet: Vec<u8>,
    pub denied: Option<String>,
}

impl Names {
    /// Answer one query. `None` if it deserves no answer. Nothing is ever looked up.
    pub fn answer(&mut self, q: &[u8], known: impl Fn(&Name) -> bool) -> Option<Answer> {
        const FORMERR: u8 = 1;
        const SERVFAIL: u8 = 2;
        const NXDOMAIN: u8 = 3;
        const NOTIMP: u8 = 4;
        let head = q.get(..12)?;
        if head[2] & 0x80 != 0 {
            return None; // a response
        }
        let reply = |rcode: u8, question: &[u8], ip: Option<Ipv4Addr>| {
            let mut p = Vec::with_capacity(12 + question.len() + 16);
            p.extend([head[0], head[1], 0x80 | head[2] & 0x79, 0x80 | rcode]);
            p.extend([0, !question.is_empty() as u8, 0, ip.is_some() as u8, 0, 0, 0, 0]);
            p.extend(question);
            if let Some(ip) = ip {
                p.extend([0xc0, 12, 0, 1, 0, 1]);
                p.extend(TTL.to_be_bytes());
                p.extend([0, 4]);
                p.extend(ip.octets());
            }
            p
        };
        let plain = |rcode, question: &[u8], ip| Some(Answer { packet: reply(rcode, question, ip), denied: None });
        if head[2] >> 3 & 15 != 0 {
            return plain(NOTIMP, &[], None);
        }
        let count = |i: usize| u16::from_be_bytes([head[i], head[i + 1]]);
        let Some((name, end)) = question(q).filter(|_| (count(4), count(6), count(8)) == (1, 0, 0)) else {
            return plain(FORMERR, &[], None);
        };
        let (question, kind, class) = (&q[12..end], &q[end - 4..end - 2], &q[end - 2..end]);
        if class != [0, 1] {
            return plain(FORMERR, &[], None);
        }
        let Some(n) = Name::parse(&name).filter(known) else {
            let denied = Some(String::from_utf8_lossy(&name).into_owned());
            return Some(Answer { packet: reply(NXDOMAIN, question, None), denied });
        };
        if kind != [0, 1] {
            return plain(0, question, None);
        }
        match self.address(n) {
            Some(ip) => plain(0, question, Some(ip)),
            None => plain(SERVFAIL, question, None),
        }
    }
    /// Take over what `answer` did when it gave this packet, for a machine that is replayed: the policy may be another by now.
    /// False if the packet is not from there.
    #[must_use]
    pub fn learn(&mut self, packet: &[u8]) -> bool {
        if packet.get(7) != Some(&1) {
            return true; // no address
        }
        let ip = packet.last_chunk::<4>().map(|ip| Ipv4Addr::from(*ip));
        let n = question(packet).and_then(|(n, _)| Name::parse(&n));
        n.is_some_and(|n| self.address(n) == ip)
    }
    /// The address that stands for `n`.
    fn address(&mut self, n: Name) -> Option<Ipv4Addr> {
        let i = match self.0.iter().position(|x| *x == n) {
            Some(i) => i,
            None if self.0.len() >= MAX_NAMES => return None,
            None => {
                Arc::make_mut(&mut self.0).push(n);
                self.0.len() - 1
            }
        };
        Some(Ipv4Addr::from(BASE + 1 + i as u32))
    }
    /// What the guest means by connecting to `ip`. `None` for a made-up address that stands for nothing.
    pub fn target(&self, ip: IpAddr) -> Option<Target> {
        let ip = plain(ip);
        match ip {
            IpAddr::V4(a) if u32::from(a) >> 17 == BASE >> 17 => {
                let i = (u32::from(a) - BASE).checked_sub(1)?;
                self.0.get(i as usize).cloned().map(Target::Name)
            }
            _ => Some(Target::Ip(ip)),
        }
    }
    pub fn encode(&self) -> Vec<u8> {
        self.0.iter().flat_map(|n| [n.as_str().as_bytes(), b"\n"].concat()).collect()
    }
    pub fn decode(b: &[u8]) -> Option<Names> {
        let v: Option<Vec<Name>> = b.split_inclusive(|c| *c == b'\n').map(|l| Name::parse(l.strip_suffix(b"\n")?)).collect();
        v.filter(|v| v.len() <= MAX_NAMES).map(|v| Names(v.into()))
    }
}

/// The name in the question section, dotted, and where the section ends.
fn question(q: &[u8]) -> Option<(Vec<u8>, usize)> {
    let (mut at, mut name) = (12, Vec::new());
    loop {
        let n = *q.get(at)? as usize;
        at += 1;
        if n == 0 {
            break;
        }
        // Compression makes no sense in the first name of a packet.
        if n > 63 || name.len() + n > 254 {
            return None;
        }
        let l = q.get(at..at + n)?;
        // A dot inside a label would read as two labels.
        name.extend(l.iter().map(|c| if *c == b'.' { b'?' } else { *c }));
        name.push(b'.');
        at += n;
    }
    q.get(at..at + 4)?;
    Some((name, at + 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(name: &[u8], kind: u16) -> Vec<u8> {
        let mut q = vec![0xab, 0xcd, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for l in name.split(|c| *c == b'.').filter(|l| !l.is_empty()) {
            q.push(l.len() as u8);
            q.extend(l);
        }
        q.push(0);
        q.extend(kind.to_be_bytes());
        q.extend([0, 1]);
        q
    }
    fn ok(n: &Name) -> bool {
        n.as_str().ends_with("pypi.org")
    }
    fn rcode(a: &Answer) -> (u8, u8) {
        (a.packet[3] & 15, a.packet[7])
    }
    fn addr(a: &Answer) -> IpAddr {
        IpAddr::V4(<[u8; 4]>::try_from(&a.packet[a.packet.len() - 4..]).unwrap().into())
    }

    #[test]
    fn allowed_names_get_a_stable_address() {
        let mut n = Names::default();
        let a = n.answer(&query(b"PyPI.org", 1), ok).unwrap();
        assert_eq!((rcode(&a), a.denied.as_ref()), ((0, 1), None));
        assert_eq!(&a.packet[..2], &[0xab, 0xcd]);
        assert_eq!(addr(&a).to_string(), "198.18.0.1");
        assert_eq!(n.target(addr(&a)), Some(Target::Name(Name::parse(b"pypi.org").unwrap())));
        let b = n.answer(&query(b"files.pypi.org", 1), ok).unwrap();
        assert_ne!(addr(&a), addr(&b));
        assert_eq!(addr(&n.answer(&query(b"pypi.org", 1), ok).unwrap()), addr(&a));
    }
    #[test]
    fn answers_rebuild_the_table_under_another_policy() {
        let (mut n, mut replayed) = (Names::default(), Names::default());
        let asked =
            [(&b"a.pypi.org"[..], 28), (b"no.example", 1), (b"b.pypi.org", 1), (b"a.pypi.org", 1), (b"b.pypi.org", 1), (b"c.pypi.org", 16)];
        for (name, kind) in asked {
            assert!(replayed.learn(&n.answer(&query(name, kind), ok).unwrap().packet));
            assert_eq!(replayed, n, "{kind}");
        }
        // Where another address would come out, the log does not belong to this machine.
        let a = Names::default().answer(&query(b"z.pypi.org", 1), ok).unwrap().packet;
        assert!(!replayed.learn(&a));
        assert!(!replayed.learn(&a[..a.len() - 1]) && !replayed.learn(&[1; 8]) && !replayed.learn(&[0, 0, 0, 0, 0, 0, 0, 1]));
    }
    #[test]
    fn a_clone_goes_its_own_way() {
        let mut n = Names::default();
        let a = n.answer(&query(b"a.pypi.org", 1), ok).unwrap();
        let mut fork = n.clone();
        let (b, c) = (n.answer(&query(b"b.pypi.org", 1), ok).unwrap(), fork.answer(&query(b"c.pypi.org", 1), ok).unwrap());
        assert_eq!(addr(&b), addr(&c), "same number, different meaning");
        assert_ne!(n.target(addr(&b)), fork.target(addr(&c)));
        assert_eq!(n.target(addr(&a)), fork.target(addr(&a)));
        assert_eq!(Names::decode(&n.encode()), Some(n));
        assert_eq!(Names::decode(b"pypi.org"), None);
    }
    #[test]
    fn other_types_have_no_data() {
        for kind in [28, 65, 64, 16, 255] {
            assert_eq!(rcode(&Names::default().answer(&query(b"pypi.org", kind), ok).unwrap()), (0, 0), "{kind}");
        }
    }
    #[test]
    fn denied_and_impossible_names_do_not_exist() {
        let mut n = Names::default();
        for name in [&b"evil.example"[..], b"metadata.google.internal", b"localhost", b"1.2.3.4", b"", b"pypi\xff.pypi.org"] {
            for kind in [1, 28] {
                let a = n.answer(&query(name, kind), ok).unwrap();
                assert_eq!(rcode(&a), (3, 0), "{name:?}");
                assert!(a.denied.is_some());
            }
        }
        // One label "x.pypi" is not the name x.pypi.org.
        let mut q = vec![0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 6];
        q.extend(b"x.pypi\x03org\0\0\x01\0\x01");
        assert_eq!(rcode(&n.answer(&q, ok).unwrap()), (3, 0));
        assert_eq!(n, Names::default());
    }
    #[test]
    fn malformed_queries() {
        let mut n = Names::default();
        let good = query(b"pypi.org", 1);
        assert_eq!(n.answer(&good[..11], ok), None);
        let edit = |at: usize, v: u8| {
            let mut q = good.clone();
            q[at] = v;
            q
        };
        assert_eq!(n.answer(&edit(2, 0x81), ok), None, "a response");
        assert_eq!(rcode(&n.answer(&edit(2, 0x28), ok).unwrap()), (4, 0), "opcode update");
        for q in [
            edit(5, 2),
            edit(5, 0),
            edit(7, 1),
            edit(9, 1),
            edit(12, 0xc0),
            edit(12, 60),
            edit(good.len() - 1, 3),
            good[..good.len() - 1].to_vec(),
        ] {
            assert_eq!(rcode(&n.answer(&q, ok).unwrap()), (1, 0));
        }
        for i in 0..good.len() {
            for v in 0..=255 {
                let _ = n.answer(&edit(i, v), ok);
                let _ = n.answer(&edit(i, v)[..i], ok);
            }
        }
    }
    #[test]
    fn edns_is_ignored() {
        let mut q = query(b"pypi.org", 1);
        q[11] = 1;
        q.extend([0, 0, 41, 4, 208, 0, 0, 0, 0, 0, 0]);
        assert_eq!(rcode(&Names::default().answer(&q, ok).unwrap()), (0, 1));
    }
    #[test]
    fn unknown_made_up_addresses_mean_nothing() {
        let n = Names::default();
        for s in ["198.18.0.0", "198.18.0.1", "198.19.255.255", "::ffff:198.18.0.1"] {
            assert_eq!(n.target(s.parse().unwrap()), None, "{s}");
        }
        for s in ["198.17.255.255", "198.20.0.0"] {
            assert_eq!(n.target(s.parse().unwrap()), Some(Target::Ip(s.parse().unwrap())));
        }
        assert_eq!(n.target("::ffff:1.2.3.4".parse().unwrap()), Some(Target::Ip("1.2.3.4".parse().unwrap())));
    }
    #[test]
    fn the_table_is_bounded() {
        let mut n = Names::default();
        for i in 0..MAX_NAMES {
            assert_eq!(rcode(&n.answer(&query(format!("n{i}.pypi.org").as_bytes(), 1), ok).unwrap()), (0, 1));
        }
        assert_eq!(rcode(&n.answer(&query(b"more.pypi.org", 1), ok).unwrap()), (2, 0));
        assert_eq!(rcode(&n.answer(&query(b"n7.pypi.org", 1), ok).unwrap()), (0, 1));
    }
    /// Whatever is asked: an answer is one to this question, and its address stands for the name in the question, read here a second
    /// time in another way.
    #[test]
    fn damaged_questions_get_no_foreign_address() {
        let mut r = crate::noise::Noise::new();
        let good = query(b"pypi.org", 1);
        let (mut names, mut given) = (Names::default(), 0);
        for _ in 0..crate::noise::rounds(50_000) {
            let q = r.damage(&good, &[b"\x04evil\x03org\0", &[0xc0, 12], &[0, 1, 0, 1], b"."]);
            let Some(a) = names.answer(&q, |_| true) else { continue };
            assert_eq!(a.packet[..2], q[..2], "the answer to another question");
            let _ = Names::default().learn(&q);
            if a.packet[7] != 1 {
                continue;
            }
            given += 1;
            let end = 12 + q[12..].iter().position(|c| *c == 0).unwrap() + 1;
            assert_eq!(a.packet[12..end + 4], q[12..end + 4]);
            let Some(Target::Name(n)) = names.target(addr(&a)) else { panic!("an address for nothing: {q:?}") };
            let wire: Vec<u8> = n.as_str().split('.').flat_map(|l| [&[l.len() as u8], l.as_bytes()].concat()).chain([0]).collect();
            assert!(wire.eq_ignore_ascii_case(&q[12..end]), "{q:?} got the address of {}", n.as_str());
        }
        assert!(given > 1000, "only {given} addresses: this looks at nothing");
        assert_eq!(Names::decode(&names.encode()).unwrap().encode(), names.encode());
    }
}
