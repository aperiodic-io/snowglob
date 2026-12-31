//! Groups of receivers. Multicast stays within the machine and its network namespace: there is nobody else on the segment behind eth0 but the
//! host, which passes nothing on. Who is a member of what lies in the socket's list of options, so that copies and stored machines have it.
//! IPv6 groups are refused, as on a machine without a route for them.
use crate::guest::Reach;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::cmsg::Ctl;
use crate::kern::{Machine, Res, K};
use crate::net::*;
use crate::ports::apart;
use crate::sockopt::{ETH, IP, IPV6, LO, PRIVATE};
use crate::state::*;
use snowglob_fs::Errno;

/// Made-up levels for the memberships by lo and by eth0. The name is the group.
const MEMBER: i32 = -10;
/// The device of IP_MULTICAST_IF, whose address is kept under the option itself.
const OUT: i32 = 20;
/// The groups of a netlink socket: 1 to 32, and the rest.
const NEWS: [i32; 2] = [21, 22];
/// Groups per socket, as Linux has it.
const MOST: usize = 20;
/// Groups that route netlink knows.
const NEWS_MOST: i32 = 39;
const NOTAVAIL: Errno = Errno(99);
const NOBUFS: Errno = Errno(105);

/// The IPv4 group that this address is.
pub fn group(ip: IpAddr) -> Option<Ipv4Addr> {
    v4(ip).filter(|a| a.is_multicast())
}
/// The device with this address.
fn device_of(net: u32, a: Ipv4Addr) -> Option<i32> {
    match a {
        _ if a.is_loopback() => Some(LO),
        GUEST_IP if net == 0 => Some(ETH),
        _ => None,
    }
}
/// The devices that a network namespace has.
fn devices(net: u32) -> std::ops::RangeInclusive<i32> {
    LO..=if net == 0 { ETH } else { LO }
}

impl Sock {
    fn member(&self, g: Ipv4Addr, dev: i32) -> bool {
        self.opt(MEMBER - dev, i32::from_le_bytes(g.octets())).is_some()
    }
    /// Does a datagram to the group reach this socket, given that the machine takes it from that device?
    fn hears(&self, net: u32, dev: i32, from: SocketAddr, to: (Ipv4Addr, u16)) -> bool {
        let Addr::Inet(a) = self.local else { return false };
        let own = plain(a.ip());
        a.port() == to.1
            && matches!(self.family, INET | INET6)
            && self.ty == DGRAM
            && !apart(self.net, net)
            && !self.v6only()
            && (any(own) || own == to.0)
            && (self.dev() == 0 || self.dev() == dev)
            && !matches!(self.remote, Addr::Inet(r) if plain(r.ip()) != plain(from.ip()) || r.port() != from.port() && r.port() != 0)
            // IP_MULTICAST_ALL, which is on at first: also what others of this machine have asked for.
            && (self.opt(IP, 49) != Some(0) || self.member(to.0, dev))
    }
    /// The groups of a netlink socket, 1 to 32 and the rest.
    pub fn news(&self) -> [u32; 2] {
        NEWS.map(|n| self.opt(PRIVATE, n).unwrap_or(0) as u32)
    }
}

impl Machine {
    /// Who gets a datagram that was sent to a group by this device: nobody if there is no member at all, else whoever listens at the port.
    pub fn group_hears(&self, net: u32, dev: i32, from: SocketAddr, to: (Ipv4Addr, u16)) -> Vec<u32> {
        if !self.socks.iter().any(|(_, s)| !apart(s.net, net) && s.member(to.0, dev)) {
            return Vec::new();
        }
        self.socks.iter().filter(|(_, s)| s.hears(net, dev, from, to)).map(|(i, _)| i).collect()
    }
}

impl K<'_> {
    /// The options about groups, of IPv4 and IPv6: joining and leaving. By source is refused.
    pub fn group_opt(&mut self, id: u32, l: i32, n: i32, va: u64, len: i32) -> Res {
        let s = self.s(id)?;
        let net = s.net;
        if s.ty == STREAM && matches!((l, n), (IP, 35 | 36) | (IPV6, 20 | 21)) {
            return Err(Errno(71)); // EPROTO
        }
        let least = match n {
            35 | 36 => 8,
            39 | 40 => 12,
            20 | 21 => 20,
            46 | 47 => 264,
            _ => 136,
        };
        if len < least {
            return Err(Errno::EINVAL);
        }
        let b = self.bytes(va, if len >= 12 && least == 8 { 12 } else { least as usize })?;
        let four = |at: usize| [b[at], b[at + 1], b[at + 2], b[at + 3]];
        // ip_mreq, ip_mreqn, or group_req.
        let (g, at, dev) = match (l, n) {
            (IP, 35 | 36) => (four(0), Ipv4Addr::from(four(4)), if b.len() >= 12 { i32::from_le_bytes(four(8)) } else { 0 }),
            (IP, 42 | 45) if b[8] as u16 != INET || b[9] != 0 => return Err(Errno::EINVAL),
            (IP, 42 | 45) => (four(12), Ipv4Addr::UNSPECIFIED, i32::from_le_bytes(four(0))),
            (IP, 39) if !Ipv4Addr::from(four(0)).is_multicast() => return Err(Errno::EINVAL),
            _ => return Err(if matches!(n, 39 | 42 | 46 | 20) { Errno::ENODEV } else { NOTAVAIL }),
        };
        let (g, join) = (Ipv4Addr::from(g), matches!(n, 35 | 42));
        if join && !g.is_multicast() {
            return Err(Errno::EINVAL);
        }
        // Named by nothing, it's the one that leads out.
        let anywhere = dev == 0 && at.is_unspecified();
        let dev = match dev {
            0 if anywhere => (net == 0).then_some(ETH),
            0 => device_of(net, at),
            d => devices(net).contains(&d).then_some(d),
        };
        let dev = dev.ok_or(if join || anywhere { Errno::ENODEV } else { NOTAVAIL })?;
        let (level, name) = (MEMBER - dev, i32::from_le_bytes(g.octets()));
        let s = self.s_mut(id)?;
        let had = s.member(g, dev);
        if !join {
            s.opts.retain(|o| (o.0, o.1) != (level, name));
            return if had { Ok(0) } else { Err(NOTAVAIL) };
        }
        if had {
            return Err(Errno::EADDRINUSE);
        }
        if s.opts.iter().filter(|o| o.0 < MEMBER).count() >= MOST {
            return Err(NOBUFS);
        }
        s.opts.push((level, name, 1));
        Ok(0)
    }
    /// IP_MULTICAST_IF: an address, or an address and the number of a device.
    pub fn group_out(&mut self, id: u32, va: u64, len: i32) -> Res {
        let s = self.s(id)?;
        let (net, bound) = (s.net, s.dev());
        let a = Ipv4Addr::from(self.get_u32(if len >= 8 { va.wrapping_add(4) } else { va })?.to_le_bytes());
        let n = if len >= 12 { self.get_u32(va.wrapping_add(8))? as i32 } else { 0 };
        let dev = match n {
            0 if a.is_unspecified() => 0,
            0 => device_of(net, a).ok_or(NOTAVAIL)?,
            d if devices(net).contains(&d) => d,
            _ => return Err(NOTAVAIL),
        };
        if dev != 0 && bound != 0 && dev != bound {
            return Err(Errno::EINVAL);
        }
        let s = self.s_mut(id)?;
        s.put_opt(IP, 32, i32::from_le_bytes(a.octets()));
        s.put_opt(PRIVATE, OUT, dev);
        Ok(0)
    }
    /// The way of a datagram to a group: the device it leaves by, and the address it comes from.
    pub fn group_way(&self, id: u32, ctl: &Ctl) -> Result<(i32, Ipv4Addr), Errno> {
        let s = self.s(id)?;
        let own = |ip: Option<IpAddr>| ip.and_then(v4).filter(|a| !a.is_unspecified() && !a.is_multicast());
        let named = |d: i32| (d != 0).then_some(d);
        let bound = named(ctl.dev).or(named(s.dev()));
        let chosen = named(s.opt(PRIVATE, OUT).unwrap_or(0)).filter(|_| bound.is_none());
        let from = own(ctl.src)
            .or(own(s.own_ip()))
            .or(own(s.opt(IP, 32).filter(|_| chosen.is_some()).map(|a| Ipv4Addr::from(a.to_le_bytes()).into())));
        // A socket that has an address sends by the device that has it too.
        let dev = bound.or(chosen).or(from.and_then(|a| device_of(s.net, a))).unwrap_or(ETH);
        if !devices(s.net).contains(&dev) || s.net != 0 && !self.net_up(s.net) {
            return Err(Errno::ENETUNREACH);
        }
        Ok((dev, from.unwrap_or_else(|| self.source_of(s.net))))
    }
    /// Where a datagram to a group comes from if nobody says it. A loopback address isn't one for that, also not on lo: Linux takes
    /// the machine's first other one, and none at all in a network that has only those.
    fn source_of(&self, net: u32) -> Ipv4Addr {
        if net == 0 {
            return GUEST_IP;
        }
        let first = self.m.nets.get(net).and_then(|n| n.addrs.iter().find(|a| a.1[0] != 127));
        first.map_or(Ipv4Addr::UNSPECIFIED, |a| a.1.into())
    }
    /// Netlink: join or leave one group by its number.
    pub fn news_opt(&mut self, id: u32, join: bool, n: i32) -> Res {
        if !(1..=NEWS_MOST).contains(&n) {
            return Err(Errno::EINVAL);
        }
        let s = self.s_mut(id)?;
        let (part, bit) = ((n - 1) as usize / 32, 1 << ((n - 1) % 32));
        let old = s.news()[part];
        s.put_opt(PRIVATE, NEWS[part], if join { old | bit } else { old & !bit } as i32);
        Ok(0)
    }
    /// Netlink: `bind` says which of the first 32 groups it wants.
    pub fn news_bind(&mut self, id: u32, groups: u32) -> Result<(), Errno> {
        let s = self.s_mut(id)?;
        if groups != s.news()[0] {
            s.put_opt(PRIVATE, NEWS[0], groups as i32);
        }
        Ok(())
    }
    /// NETLINK_LIST_MEMBERSHIPS: the bits, once it ever had one, and their length.
    pub fn news_list(&mut self, id: u32, va: u64, room: i32) -> Result<u32, Errno> {
        let s = self.s(id)?;
        if NEWS.iter().all(|n| s.opt(PRIVATE, *n).is_none()) {
            return Ok(0);
        }
        for (i, w) in s.news().into_iter().enumerate().take(room.max(0) as usize / 4) {
            self.put_u32(va.wrapping_add(i as u64 * 4), w)?;
        }
        Ok(8)
    }
}
