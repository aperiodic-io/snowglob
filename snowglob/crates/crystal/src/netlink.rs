//! Route netlink: links, addresses and routes, as `getifaddrs`, `if_nameindex` and `ip` ask for them, and the little that a
//! sandbox needs to bring up the loopback device of its own network namespace. Each request is answered at once into the
//! asking socket's own queue. What a socket sees is its own namespace: the first has loopback and one more device, any
//! other has loopback alone, which is down at first. Nothing else can be changed.
use crate::guest::Iov;
use crate::kern::*;
use crate::net::{GUEST_IP, INET};
use crate::nspace::*;
use crate::state::*;
use snowglob_fs::{cap, Errno};
use std::sync::Arc;

pub const NETLINK: u16 = 16;
const EOPNOTSUPP: Errno = Errno(95);
const NODEV: Errno = Errno(19);
const NEWLINK: u16 = 16;
const NEWADDR: u16 = 20;
const ACK: u16 = 4;
const MULTI: u16 = 2;
const DUMP: u16 = 0x300;
/// Of a request; Linux takes about 200 KB.
const MOST: usize = 65536;

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}
/// The attributes after a header, as (type, content).
fn attrs(mut b: &[u8]) -> Option<Vec<(u16, &[u8])>> {
    let mut v = vec![];
    while b.len() >= 4 {
        let n = u16_at(b, 0) as usize;
        v.push((u16_at(b, 2), b.get(4..n)?));
        b = b.get((n + 3) & !3..).unwrap_or(&[]);
    }
    Some(v)
}

/// `struct sockaddr_nl`.
pub fn nl_addr(port: u32, groups: u32) -> Vec<u8> {
    let mut b = vec![NETLINK as u8, 0, 0, 0];
    b.extend(port.to_le_bytes());
    b.extend(groups.to_le_bytes());
    b
}

fn attr(b: &mut Vec<u8>, ty: u16, v: &[u8]) {
    b.extend((v.len() as u16 + 4).to_le_bytes());
    b.extend(ty.to_le_bytes());
    b.extend_from_slice(v);
    b.resize(b.len().next_multiple_of(4), 0);
}
/// index, name, type, flags, hardware address, broadcast, MTU
type Link = (u32, &'static str, u16, u32, [u8; 6], [u8; 6], u32);
const LO: usize = 0;
/// UP and what follows from it: LOWER_UP and RUNNING.
const UP: u32 = 0x10041;
const LINKS: [Link; 2] =
    [(1, "lo", 772, 0x10049, [0; 6], [0; 6], 65536), (2, "eth0", 1, 0x11043, [0x02, 0, 0x0a, 0, 0x02, 0x0f], [0xff; 6], 1500)];
/// The devices of a network namespace.
fn links(net: u32, up: bool) -> Vec<Link> {
    let mut l = LINKS.to_vec();
    if !up {
        l[LO].3 &= !UP;
    }
    l.truncate(if net == 0 { 2 } else { 1 });
    l
}
fn link(l: &Link) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(l.2.to_le_bytes());
    b.extend(l.0.to_le_bytes());
    b.extend(l.3.to_le_bytes());
    b.extend([0; 4]);
    attr(&mut b, 3, &[l.1.as_bytes(), &[0]].concat());
    attr(&mut b, 13, &1000u32.to_le_bytes());
    attr(
        &mut b,
        16,
        &[if l.3 & 1 == 0 {
            2
        } else if l.0 == 1 {
            0
        } else {
            6
        }],
    );
    attr(&mut b, 4, &l.6.to_le_bytes());
    attr(&mut b, 1, &l.4);
    attr(&mut b, 2, &l.5);
    attr(&mut b, 6, if l.3 & 1 == 0 { b"noop\0" } else { b"noqueue\0" });
    b
}
fn addr(index: u32, ip: &[u8], bits: u8, label: &[u8]) -> Vec<u8> {
    // Permanent; scope host for loopback.
    let mut b = vec![if ip.len() == 4 { 2 } else { 10 }, bits, 0x80, if index == 1 { 254 } else { 0 }];
    b.extend(index.to_le_bytes());
    attr(&mut b, 1, ip);
    if ip.len() == 4 {
        attr(&mut b, 2, ip);
        if index != 1 {
            attr(&mut b, 4, &[ip[0], ip[1], ip[2], 255]);
        }
        attr(&mut b, 3, &[label, &[0]].concat());
    }
    attr(&mut b, 8, &0x80u32.to_le_bytes());
    b
}
/// Replies to one request body: (type, payload), or an error.
fn answer(links: &[Link], addrs: &[(Arc<[u8]>, u32, [u8; 4])], ty: u16, flags: u16, p: &[u8]) -> Result<Vec<(u16, Vec<u8>)>, Errno> {
    let family = p.first().copied().unwrap_or(0);
    let dump = flags & DUMP != 0;
    match ty {
        18 if dump => Ok(links.iter().map(|l| (16, link(l))).collect()),
        18 => {
            let index = p.get(4..8).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
            let (mut at, mut name) = (16, None);
            while let Some(h) = p.get(at..at + 4) {
                let (n, t) = (u16::from_le_bytes([h[0], h[1]]) as usize, u16::from_le_bytes([h[2], h[3]]));
                let Some(v) = p.get(at + 4..at + n.max(4)) else { break };
                if t == 3 {
                    name = Some(v.split(|c| *c == 0).next().unwrap_or(v));
                }
                at += n.max(4).next_multiple_of(4);
            }
            let l = links.iter().find(|l| if index != 0 { l.0 == index } else { Some(l.1.as_bytes()) == name });
            Ok(vec![(16, link(l.ok_or(NODEV)?))]) // ENODEV
        }
        22 if dump => {
            let want = |ip: &[u8]| family == 0 || family == if ip.len() == 4 { 2 } else { 10 };
            let mut out: Vec<(u16, Vec<u8>)> = vec![];
            let base: [(u32, &[u8], u8, &[u8]); 3] = [
                (1, &[127, 0, 0, 1], 8, b"lo"),
                (2, &GUEST_IP.octets(), 24, b"eth0"),
                (1, &std::net::Ipv6Addr::LOCALHOST.octets(), 128, b"lo"),
            ];
            for (idx, ip, bits, label) in &base {
                if want(ip) && links.iter().any(|l| l.0 == *idx && l.3 & 1 != 0) {
                    // The owner may have replaced the device's own address.
                    let replaced = addrs.iter().any(|(n, i, _)| *i == *idx && n.as_ref() == *label);
                    if !replaced {
                        out.push((20, addr(*idx, ip, *bits, label)));
                    }
                }
            }
            for (name, idx, a) in addrs {
                let bits = if *idx == 1 { 8 } else { 24 };
                if want(a) && links.iter().any(|l| l.0 == *idx && l.3 & 1 != 0) {
                    out.push((20, addr(*idx, a, bits, name)));
                }
            }
            Ok(out)
        }
        // Routes, neighbours, rules, queueing: none.
        26 | 30 | 34 | 38 | 42 | 46 if dump => Ok(vec![]),
        16..=127 if ty % 4 != 2 => Err(Errno::EPERM),
        _ => Err(Errno::ENOTSUP),
    }
}

impl K<'_> {
    pub fn nl_bind(&mut self, id: u32, va: u64, len: u64) -> Res {
        if (len as u32) < 12 {
            return Err(Errno::EINVAL);
        }
        let b: [u8; 12] = self.get_n(va)?;
        if u16_at(&b, 0) != NETLINK {
            return Err(Errno::EINVAL);
        }
        let had = self.m.socks.get(id).ok_or(Errno::EBADF)?.nl_port;
        if had == 0 {
            self.nl_name(id, u32_at(&b, 4))?;
        } else if u32_at(&b, 4) != had {
            return Err(Errno::EINVAL);
        }
        // News of devices and addresses. In a machine's first network nothing ever changes.
        self.news_bind(id, u32_at(&b, 8))?;
        Ok(0)
    }
    /// Give a socket its number: the one asked for, or that of the process, or any.
    fn nl_name(&mut self, id: u32, want: u32) -> Result<u32, Errno> {
        let s = self.m.socks.get(id).ok_or(Errno::EBADF)?;
        if s.nl_port != 0 {
            return Ok(s.nl_port);
        }
        let net = s.net;
        let taken = |p: u32| self.m.socks.iter().any(|(_, s)| s.family == NETLINK && s.net == net && s.nl_port == p);
        let port = if want != 0 {
            want
        } else {
            std::iter::once(self.vp(self.pid())).chain(0xffff_0000..).find(|&p| p != 0 && !taken(p)).ok_or(Errno::EADDRINUSE)?
        };
        if taken(port) {
            return Err(Errno::EADDRINUSE);
        }
        self.m.socks.get_mut(id).ok_or(Errno::EBADF)?.nl_port = port;
        Ok(port)
    }
    /// The devices that a socket sees.
    fn nl_links(&self, id: u32) -> Result<Vec<Link>, Errno> {
        let net = self.m.socks.get(id).ok_or(Errno::EBADF)?.net;
        Ok(links(net, self.m.nets.get(net).ok_or(Errno::EINVAL)?.up))
    }
    /// The same by `ioctl` on any socket, which is how Java and older programs ask.
    pub fn if_ioctl(&mut self, id: u32, cmd: u32, arg: u64) -> Res {
        let inet = |a: [u8; 4]| [&[2, 0, 0, 0][..], &a, &[0; 8]].concat();
        let entry = |name: &[u8], v: &[u8]| {
            let mut b = [0u8; 40];
            b[..name.len()].copy_from_slice(name);
            b[16..16 + v.len()].copy_from_slice(v);
            b
        };
        let links = self.nl_links(id)?;
        let net = self.s(id)?.net;
        if cmd == 0x8912 {
            // SIOCGIFCONF: a length and a place for all of them; without a place only the length.
            let (room, to) = (self.get_u32(arg)? as usize, self.get_u64(arg.wrapping_add(8))?);
            let empty = vec![];
            let addrs = &self.m.nets.get(net).map_or(&empty, |n| &n.addrs);
            let mut all: Vec<u8> = vec![];
            for l in links.iter().filter(|l| l.3 & 1 != 0) {
                let own = addrs.iter().find(|(n, idx, _)| *idx == l.0 && n.as_ref() == l.1.as_bytes()).map(|(_, _, a)| *a);
                let primary = own.unwrap_or(if l.0 == 1 { [127, 0, 0, 1] } else { GUEST_IP.octets() });
                all.extend_from_slice(&entry(l.1.as_bytes(), &inet(primary)));
                for (name, _, a) in addrs.iter().filter(|(n, idx, _)| *idx == l.0 && n.as_ref() != l.1.as_bytes()) {
                    all.extend_from_slice(&entry(name, &inet(*a)));
                }
            }
            let n = if to == 0 { all.len() } else { all.len().min(room / 40 * 40) };
            if to != 0 {
                self.put(to, &all[..n])?;
            }
            self.put_u32(arg, n as u32)?;
            return Ok(0);
        }
        let b = self.get_n::<40>(arg)?;
        if cmd == 0x8910 {
            let index = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
            let l = links.iter().find(|l| l.0 == index).ok_or(NODEV)?;
            self.put(arg, &entry(l.1.as_bytes(), &index.to_le_bytes())[..20])?;
            return Ok(0);
        }
        let name = b[..16].split(|c| *c == 0).next().unwrap_or(&[]);
        // A name with a colon is a label; the device is the part before it.
        let device = name.split(|c| *c == b':').next().unwrap_or(name);
        let l = links.iter().find(|l| l.1.as_bytes() == device).ok_or(NODEV)?;
        // SIOCSIFFLAGS: `ifconfig lo up`, which a new network needs. As NEWLINK does it.
        if cmd == 0x8914 && l.0 == 1 {
            if !self.capable_in(self.m.nets.get(net).map_or(0, |n| n.user), cap::NET_ADMIN) {
                return Err(Errno::EPERM);
            }
            if let Some(n) = self.m.nets.get_mut(net) {
                n.up = b[16] & 1 != 0;
            }
            return Ok(0);
        }
        // SIOCSIFADDR: give a device an address, or add one under a label, in a network of the machine's own.
        if cmd == 0x8916 {
            if net == 0 || !self.capable_in(self.m.nets.get(net).map_or(0, |n| n.user), cap::NET_ADMIN) {
                return Err(Errno::EPERM);
            }
            if u16::from_le_bytes([b[16], b[17]]) != INET {
                return Err(Errno::EAFNOSUPPORT);
            }
            let addr = [b[20], b[21], b[22], b[23]];
            if let Some(n) = self.m.nets.get_mut(net) {
                let name: Arc<[u8]> = name.into();
                if let Some(e) = n.addrs.iter_mut().find(|(n, _, _)| n.as_ref() == name.as_ref()) {
                    e.2 = addr;
                } else if n.addrs.len() < 64 {
                    n.addrs.push((name, l.0, addr));
                } else {
                    return Err(Errno::ENOSPC);
                }
            }
            return Ok(0);
        }
        let empty = vec![];
        let addrs = &self.m.nets.get(net).map_or(&empty, |n| &n.addrs);
        // The address of a name: one the owner added under it, or the device's own. A label must have been added.
        let addr_of = |l: &Link| -> Result<[u8; 4], Errno> {
            match addrs.iter().find(|(n, _, _)| n.as_ref() == name) {
                Some((_, _, a)) => Ok(*a),
                None if name.contains(&b':') => Err(NODEV),
                None => Ok(if l.0 == 1 { [127, 0, 0, 1] } else { GUEST_IP.octets() }),
            }
        };
        let v = match cmd {
            0x8913 => (l.3 as u16).to_le_bytes().to_vec(),
            0x8915 | 0x8919 | 0x891b if l.3 & 1 == 0 => return Err(Errno(99)), // EADDRNOTAVAIL
            0x8915 => inet(addr_of(l)?),
            0x8919 => {
                let a = addr_of(l)?;
                inet(if l.0 == 1 { [0; 4] } else { [a[0], a[1], a[2], 255] })
            }
            0x891b => inet(if l.0 == 1 { [255, 0, 0, 0] } else { [255, 255, 255, 0] }),
            0x891d => vec![0; 4],
            0x8921 => l.6.to_le_bytes().to_vec(),
            0x8927 => [&l.2.to_le_bytes()[..], &l.4].concat(),
            0x8933 => l.0.to_le_bytes().to_vec(),
            0x8942 => 1000u32.to_le_bytes().to_vec(),
            // Questions to the driver of a network card: there is none.
            0x8946..=0x8948 => return Err(Errno::ENOTSUP),
            _ => return Err(Errno::EPERM),
        };
        self.put(arg.wrapping_add(16), &v)?;
        Ok(0)
    }
    /// The address of a message: only the kernel is there.
    pub fn nl_to(&mut self, va: u64, len: u64) -> Result<(), Errno> {
        if !(12..=128).contains(&(len as u32)) {
            return Err(Errno::EINVAL);
        }
        let b: [u8; 12] = self.get_n(va)?;
        match (u16_at(&b, 0), u32_at(&b, 4), u32_at(&b, 8)) {
            (NETLINK, 0, 0) => Ok(()),
            (NETLINK, 0, _) => Err(Errno::EPERM),
            (NETLINK, ..) => Err(Errno::ECONNREFUSED),
            _ => Err(Errno::EINVAL),
        }
    }
    pub fn nl_send(&mut self, id: u32, iov: &Iov) -> Res {
        let len = iov.len();
        if len == 0 {
            return Err(Errno::ENODATA);
        }
        if len > MOST {
            return Err(Errno::EMSGSIZE);
        }
        let port = self.nl_name(id, 0)?;
        let mut b = Vec::with_capacity(len);
        // SAFETY: `n` readable bytes, copied once.
        self.gather(iov, 0, len, |p| p.push_to(&mut b))?;
        if b.len() < len {
            return Err(Errno::EFAULT);
        }
        let mut at = 0;
        while at + 16 <= len {
            let n = u32_at(&b, at) as usize;
            if n < 16 || n > len - at {
                break;
            }
            let msg = &b[at..at + n];
            let (ty, flags, seq) = (u16_at(msg, 4), u16_at(msg, 6), u32_at(msg, 8));
            let mut o: Vec<u8> = vec![];
            let mut put = |ty: u16, flags: u16, p: &[u8]| {
                o.extend((p.len() as u32 + 16).to_le_bytes());
                o.extend(ty.to_le_bytes());
                o.extend(flags.to_le_bytes());
                o.extend(seq.to_le_bytes());
                o.extend(port.to_le_bytes());
                o.extend_from_slice(p);
                o.resize(o.len().next_multiple_of(4), 0);
            };
            // The third of each kind asks, the others change. Without even a family nothing is done.
            let done = if ty >= 128 {
                Err(EOPNOTSUPP)
            } else if n == 16 && ty >= 16 {
                Ok(flags & ACK != 0)
            } else if ty >= 16 && ty % 4 == 2 {
                let net = self.s(id)?.net;
                let empty = vec![];
                let addrs = &self.m.nets.get(net).map_or(&empty, |n| &n.addrs);
                answer(&self.nl_links(id)?, addrs, ty, flags, &msg[16..]).map(|v| {
                    let many = if flags & DUMP != 0 { MULTI } else { 0 };
                    v.iter().for_each(|(t, p)| put(*t, many, p));
                    if many != 0 {
                        put(3, MULTI, &[0; 4]);
                    }
                    flags & ACK != 0 && many == 0
                })
            } else {
                self.nl_do(id, msg).map(|_| flags & ACK != 0)
            };
            let listed = matches!(done, Ok(false));
            match done {
                Ok(false) => {}
                // Its header comes back with a success, the whole request with an error.
                Ok(true) => put(2, 0x100, &[&[0; 4], &msg[..16]].concat()),
                Err(e) => put(2, 0, &[&(-e.0).to_le_bytes()[..], msg].concat()),
            }
            // The end of a list is a message of its own, as Linux sends it. Some programs look for it only at the start of one.
            let end = if ty >= 16 && ty % 4 == 2 && flags & DUMP != 0 && listed { o.split_off(o.len() - 20) } else { vec![] };
            for o in [o, end].into_iter().filter(|o| !o.is_empty()) {
                self.m.weigh();
                let fits = self.m.message_fits(o.len(), self.s(id)?.rq_bytes);
                let s = self.m.socks.get_mut(id).ok_or(Errno::EBADF)?;
                if !fits || s.rq_bytes + o.len() + crate::net::MSG_COST > 1 << 20 {
                    return Err(Errno::ENOBUFS);
                }
                s.rq_bytes += o.len() + crate::net::MSG_COST;
                s.rq.push_back(Msg { data: o, from: Addr::None, files: vec![], cred: (0, 0, 0), way: Default::default(), owner: (0, 0) });
                s.rgen += 1;
                self.m.wake(Chan::SockR(id));
            }
            at += (n + 3) & !3;
        }
        Ok(len as u64)
    }
    fn nl_do(&mut self, id: u32, msg: &[u8]) -> Result<(), Errno> {
        let net = self.m.socks.get(id).ok_or(Errno::EBADF)?.net;
        let n = self.m.nets.get(net).ok_or(Errno::EINVAL)?;
        let (up, user) = (n.up, n.user);
        let ty = u16_at(msg, 4);
        // Below 16 are messages about messages, which nobody answers.
        if ty < 16 {
            return Ok(());
        }
        if (ty - 16) % 4 != 2 && !capable_in(self.m, self.creds().cred(), user, cap::NET_ADMIN) {
            return Err(Errno::EPERM);
        }
        match ty {
            NEWADDR if msg.len() >= 24 => {
                let list = attrs(&msg[24..]).ok_or(Errno::EINVAL)?;
                let lo = |a: &(u16, &[u8])| matches!(a.0, 1 | 2) && a.1 == [127, 0, 0, 1];
                if msg[16] != 2 || msg[17] != 8 || u32_at(msg, 20) != 1 || list.is_empty() || !list.iter().all(lo) {
                    return Err(EOPNOTSUPP);
                }
                // The device gets this address when it comes up, asked for or not.
                if up {
                    Err(Errno::EEXIST)
                } else {
                    Ok(())
                }
            }
            NEWLINK if msg.len() >= 32 => {
                let (flags, change) = (u32_at(msg, 24), u32_at(msg, 28));
                if u32_at(msg, 20) != 1 {
                    return Err(if u32_at(msg, 20) > 1 { Errno(19) } else { EOPNOTSUPP });
                }
                if msg.len() > 32 || flags & !1 != 0 || !matches!(change, 0 | 1 | u32::MAX) {
                    return Err(EOPNOTSUPP);
                }
                if let Some(n) = self.m.nets.get_mut(net) {
                    n.up = flags & 1 != 0;
                }
                Ok(())
            }
            _ => Err(EOPNOTSUPP),
        }
    }
}
