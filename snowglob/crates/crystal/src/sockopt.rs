//! Socket options. Each one is in `rule`: it works, or it is refused with the errno that an older Linux gives, for which programs have a way out.
//! Never is an option taken that then does nothing, unless nothing is all it can do here: a hint, or news that never comes.
use crate::guest::Reach;
use snowglob_fs::{cap, Errno};

use crate::cmsg::Way;
use crate::kern::{Res, K};
use crate::net::*;
use crate::netlink::NETLINK;
use crate::state::*;

pub const SOCKET: i32 = 1;
pub const IP: i32 = 0;
pub const IPV6: i32 = 41;
pub const TCP: i32 = 6;
pub const UDP: i32 = 17;
const NETLINK_LEVEL: i32 = 270;

pub const IP_RECVERR: i32 = 11;
pub const IPV6_RECVERR: i32 = 25;
pub const UDP_CORK: i32 = 1;
pub const UDP_SEGMENT: i32 = 103;
pub const UDP_GRO: i32 = 104;
pub const RCVLOWAT: i32 = 18;
/// SO_TIMESTAMP and SO_TIMESTAMPNS, and both with 64 bits on every machine. A socket has one of them; the option is kept under the first name.
const STAMPS: [i32; 4] = [29, 35, 63, 64];
pub const NET_RAW: u32 = 13;
/// Made-up level: what the kernel notes in the list of options itself.
pub const PRIVATE: i32 = -1;
/// A connect returned EINPROGRESS.
pub const CONNECTING: i32 = 1;
/// A TCP connection that was reset, in either direction.
pub const RESET: i32 = 2;
/// The second half of SO_LINGER.
pub const LINGER_TIME: i32 = 1013;
/// Numbers of the devices.
pub const LO: i32 = 1;
pub const ETH: i32 = 2;
/// SO_BINDTODEVICE is kept as SO_BINDTOIFINDEX.
const DEVICE: i32 = 62;
/// SO_LOCK_FILTER.
const LOCK: i32 = 44;
const NOPROTO: i32 = 92;
const NOTSUP: i32 = 95;
const NOTAVAIL: i32 = 99;

/// How an option behaves.
enum Rule {
    /// 0 or 1.
    Flag(i32),
    /// A number between these, and what it is at first. Others: EINVAL.
    Num(i32, i32, i32),
    /// Can be read only.
    Read(i32),
    /// Not here: this errno for setting it. Reading says ENOPROTOOPT.
    No(i32),
    /// It is off and stays off: setting it to zero is fine, to anything else gives this errno.
    Off(i32),
}
use Rule::*;

fn rule(s: &Sock, l: i32, n: i32) -> Rule {
    let (inet, tcp) = (matches!(s.family, INET | INET6), s.family != UNIX && s.ty == STREAM);
    match (l, n) {
        // Keep-alive, checksums, priorities, busy waiting, which CPU: what they ask for is so, or only a hint. SO_DONTROUTE (5) works.
        (SOCKET, 1 | 2 | 5 | 6 | 9 | 10 | 11 | 43 | 45) => Flag(0),
        (SOCKET, 12) => Num(i32::MIN, i32::MAX, 0),
        (SOCKET, 46 | 70) => Num(0, i32::MAX, 0),
        (SOCKET, 69) => Flag(0),
        (SOCKET, 37 | 65) => Off(NOPROTO),
        (SOCKET, 60) => {
            if inet {
                Off(NOPROTO)
            } else {
                No(NOTSUP)
            }
        }
        (SOCKET, 49) => Num(i32::MIN, i32::MAX, -1),
        (SOCKET, 3) => Read(s.ty as i32),
        (SOCKET, 14) => Num(0, 0, 0),
        (SOCKET, 15) => {
            if inet {
                Flag(0)
            } else {
                Off(NOTSUP)
            }
        }
        (SOCKET, 16 | 34) => {
            if inet {
                No(NOTSUP)
            } else {
                Flag(0)
            }
        }
        (SOCKET, RCVLOWAT) => Num(0, i32::MAX, 1),
        (SOCKET, 19) => Read(1),
        // A filter would have to look at each packet.
        (SOCKET, 27) => No(2),
        (SOCKET, 68) => No(22),
        (SOCKET, 29 | 35 | 63 | 64) => {
            if tcp {
                Off(NOPROTO)
            } else {
                Flag(0)
            }
        }
        (SOCKET, 30) => Read(s.listening as i32),
        // Nothing here looks at marks: there are no rules for routes and packets.
        (SOCKET, 36) => Num(i32::MIN, i32::MAX, 0),
        // SO_PASSRIGHTS is on and stays on.
        (SOCKET, 83) if s.family == UNIX => Num(1, 1, 1),
        // SO_TXREHASH
        (SOCKET, 74) if tcp => Num(-1, 1, 1),
        (SOCKET, 38) => Read(if tcp {
            6
        } else if inet {
            17
        } else {
            0
        }),
        (SOCKET, 39) => Read(s.family as i32),
        (SOCKET, 40) => Flag(0),
        // SO_PEEK_OFF: only that there is none.
        (SOCKET, 42) => {
            if s.family == NETLINK {
                No(NOTSUP)
            } else {
                Num(i32::MIN, i32::MAX, -1)
            }
        }
        (SOCKET, LOCK) => Flag(0),
        (SOCKET, 56) => Read(0),
        (SOCKET, 41 | 72 | 75 | 82) => Off(NOPROTO),
        (SOCKET, 76) if s.family == UNIX => Off(NOPROTO),
        (IP, _) if !inet => No(NOPROTO),
        (IP, 1) => Num(-1, i32::MAX, 0),
        (IP, 2) => Num(1, 255, 64),
        (IP, 4) => Off(NOPROTO),
        (IP, 3) => Read(0),
        // Nothing is ever between these: it can be read, not set.
        (IP, 5) => Num(1, 0, 0),
        (IP, 32) if tcp => Num(1, 0, 0),
        (IP, 33) if tcp => Num(1, 0, 1),
        // IP options never arrive, nor do labels or fragments.
        (IP, 25) if tcp => No(22),
        (IP, 6 | 7 | 18 | 25) => Flag(0),
        (IP, 8 | 11 | 12 | 13 | 20 | 15 | 24) => Flag(0),
        (IP, 10) => Num(0, 5, 1),
        (IP, 19) => Off(1),
        (IP, 21 | 23 | 26 | 51) => Off(NOPROTO),
        (IP, 32) => Off(NOTAVAIL),
        (IP, 33) => Num(0, 255, 1),
        (IP, 34) => Flag(1),
        (IP, 49) => Num(0, 1, 1),
        (IP, 50) => Off(NOTAVAIL),
        (IP, 52) => Read(0),
        (IPV6, _) if s.family != INET6 => No(NOPROTO),
        (IPV6, 16) => Num(0, 255, 64),
        (IPV6, 17..=19) if tcp => No(NOPROTO),
        (IPV6, 17) => Num(0, if s.net == 0 { ETH } else { LO }, 0),
        (IPV6, 18) => Num(0, 255, 1),
        (IPV6, 19) => Num(0, 1, 1),
        (IPV6, 23) => Num(0, 5, 1),
        (IPV6, 25 | 26 | 49 | 51 | 53 | 56 | 58 | 60 | 62 | 66 | 74 | 78) => Flag(0),
        (IPV6, 29 | 70) => Flag(1),
        (IPV6, 31 | 33 | 54 | 73) => Off(NOPROTO),
        (IPV6, 67) => Num(0, 255, 0),
        (IPV6, 72) => Num(0, i32::MAX, 0),
        (IPV6, 75) => Off(1),
        (IPV6, 76) => Off(NOTAVAIL),
        (TCP, _) if !tcp => No(NOPROTO),
        // Speed only: the bytes and their order are the same.
        (TCP, 1 | 3) => Flag(0),
        (TCP, 12) => Flag(1),
        (TCP, 2) => Num(88, 32767, if s.closed() || s.listening { 536 } else { 32741 }),
        (TCP, 4) => Num(1, 32767, 7200),
        (TCP, 5) => Num(1, 32767, 75),
        (TCP, 6) => Num(1, 127, 9),
        (TCP, 7) => Num(1, 127, 6),
        (TCP, 8) => Num(i32::MIN, i32::MAX, 60),
        (TCP, 9 | 10) => Num(i32::MIN, i32::MAX, 0),
        (TCP, 16) => Num(0, 1, 0),
        (TCP, 17) => Num(0, 1, 0),
        (TCP, 18) => Num(0, i32::MAX, 0),
        (TCP, 19) => Off(NOPROTO),
        (TCP, 23) => Num(0, i32::MAX, 0),
        (TCP, 25) => Num(i32::MIN, i32::MAX, 0),
        (TCP, 30) => Off(NOTSUP),
        (TCP, 27 | 34 | 36 | 37) => Off(NOPROTO),
        (UDP, _) if tcp || !inet => No(NOPROTO),
        (UDP, UDP_CORK | 101 | 102 | UDP_GRO) => Flag(0),
        (UDP, 100) => Off(NOPROTO),
        (UDP, UDP_SEGMENT) => Num(0, 65535, 0),
        // Joining and leaving groups (mcast.rs) needs a number.
        (NETLINK_LEVEL, 1 | 2) if s.family == NETLINK => Num(1, 39, 0),
        (NETLINK_LEVEL, 4 | 5 | 10 | 11 | 12) if s.family == NETLINK => Flag(0),
        (NETLINK_LEVEL, 3 | 8) if s.family == NETLINK => Off(NOPROTO),
        _ => No(NOPROTO),
    }
}
/// TCP_DEFER_ACCEPT counts in retransmissions: up to a power of two less one.
fn defer(secs: i32) -> i32 {
    let (mut period, mut step) = (1, 1);
    while secs > period {
        step = (step * 2).min(120);
        period += step;
    }
    if secs <= 0 {
        0
    } else {
        period
    }
}
/// UDP-Lite's options are UDP's.
fn same_level(l: u64) -> i32 {
    if l as i32 == 136 {
        UDP
    } else {
        l as i32
    }
}
fn int(v: i32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
/// The names of the algorithms for congestion that a program may ask for. On loopback, and behind the host's own TCP, they make no difference.
const CONGESTION: [&[u8]; 2] = [b"cubic", b"reno"];

impl Sock {
    pub fn opt(&self, l: i32, n: i32) -> Option<i32> {
        self.opts.iter().find(|o| (o.0, o.1) == (l, n)).map(|o| o.2)
    }
    /// The value of an option as `getsockopt` shows it, if it is a simple number.
    fn shown(&self, l: i32, n: i32) -> Result<i32, Errno> {
        if l == SOCKET && STAMPS.contains(&n) {
            return Ok((self.opt(SOCKET, 29) == Some(n)) as i32);
        }
        if (l, n) == (IP, 32) && self.ty == DGRAM {
            return Ok(self.opt(l, n).unwrap_or(0)); // an address
        }
        match rule(self, l, n) {
            Flag(d) | Num(_, _, d) => Ok(self.opt(l, n).unwrap_or(d)),
            Read(v) => Ok(v),
            Off(_) => Ok(0),
            No(_) => Err(Errno(NOPROTO)),
        }
    }
    /// Are there options of this level for such a socket?
    fn has_level(&self, l: i32) -> bool {
        let inet = matches!(self.family, INET | INET6);
        match l {
            SOCKET => true,
            NETLINK_LEVEL => self.family == NETLINK,
            IP => inet,
            IPV6 => self.family == INET6,
            TCP => inet && self.ty == STREAM,
            UDP => inet && self.ty == DGRAM,
            _ => false,
        }
    }
    /// The device it is bound to, or 0.
    pub fn dev(&self) -> i32 {
        if self.opts.is_empty() {
            0
        } else {
            self.opt(SOCKET, DEVICE).unwrap_or(0)
        }
    }
    pub fn put_opt(&mut self, l: i32, n: i32, v: i32) {
        match self.opts.iter_mut().find(|o| (o.0, o.1) == (l, n)) {
            Some(o) => o.2 = v,
            None => self.opts.push((l, n, v)),
        }
    }
    /// The limit of the receive queue. Unlike Linux's it does not grow by itself. A size set explicitly may reach
    /// `SNDBUF_MAX`; what is actually given is charged to the machine's memory and `getsockopt` says what is given.
    pub fn rcvbuf(&self) -> usize {
        self.opt(SOCKET, 8).map_or(SNDBUF, |v| (v as u32 as usize).min(SNDBUF_MAX).saturating_mul(2).max(2304))
    }
    pub fn sndbuf(&self) -> usize {
        self.opt(SOCKET, 7).map_or(SNDBUF, |v| (v as u32 as usize).min(SNDBUF_MAX).saturating_mul(2).max(4608))
    }
    /// Does it want to hear by its error queue what became of a datagram to this address?
    pub fn wants_errors(&self, v4: bool) -> bool {
        self.flag(if v4 { IP } else { IPV6 }, if v4 { IP_RECVERR } else { IPV6_RECVERR })
    }
    /// The moment a message came, if that was asked for: kind and bytes of the control message.
    pub fn stamp(&self, w: &Way) -> Option<(i32, [u8; 16])> {
        let n = self.opt(SOCKET, 29).filter(|n| *n != 0 && w.time != 0)?;
        let part = if n == 29 || n == 63 { 1000 } else { 1 };
        let mut b = [0; 16];
        b[..8].copy_from_slice(&(w.time / 1_000_000_000).to_le_bytes());
        b[8..].copy_from_slice(&(w.time % 1_000_000_000 / part).to_le_bytes());
        Some((n, b))
    }
}

impl K<'_> {
    /// Some options are only for administrators of the socket's network, some only for those of the whole machine.
    fn may_set(&self, s: &Sock, l: i32, n: i32, v: i32) -> Result<(), Errno> {
        let user = self.m.nets.get(s.net).map_or(0, |n| n.user);
        let own = || self.capable_in(user, cap::NET_ADMIN) || self.capable_in(user, NET_RAW);
        let all = || self.capable_in(0, cap::NET_ADMIN);
        let ok = match (l, n) {
            (SOCKET, 1) if v != 0 && !all() => return Err(Errno::EACCES),
            (SOCKET, 12) => (0..=6).contains(&v) || own(),
            (SOCKET, 36) => own(),
            // TCP_REPAIR
            (TCP, 19) => self.capable_in(user, cap::NET_ADMIN),
            // SO_SNDBUFFORCE, SO_RCVBUFFORCE
            (SOCKET, 32 | 33) => all(),
            (SOCKET, 46 | 70) => v <= s.opt(l, n).unwrap_or(0) || all(),
            (SOCKET, 69) => v == 0 || all(),
            // What is locked stays locked, and as it is.
            (SOCKET, LOCK) => v != 0 || !s.flag(l, n),
            (SOCKET, 26 | 27 | 50) => !s.flag(SOCKET, LOCK),
            _ => true,
        };
        if ok {
            Ok(())
        } else {
            Err(Errno::EPERM)
        }
    }
    /// SO_BINDTODEVICE and SO_BINDTOIFINDEX.
    fn bind_device(&mut self, id: u32, by_name: bool, va: u64, len: i32) -> Res {
        let dev = if by_name {
            let name: Vec<u8> = self.bytes(va, len.min(15) as usize)?.into_iter().take_while(|&c| c != 0).collect();
            match &name[..] {
                b"" => 0,
                b"lo" => LO,
                b"eth0" => ETH,
                _ => -1,
            }
        } else {
            self.get_u32(va)? as i32
        };
        let s = self.s(id)?;
        let user = self.m.nets.get(s.net).map_or(0, |n| n.user);
        if s.dev() != 0 && !self.capable_in(user, NET_RAW) {
            return Err(Errno::EPERM);
        }
        if !by_name && dev < 0 {
            return Err(Errno::EINVAL);
        }
        if !(0..=if s.net == 0 { ETH } else { LO }).contains(&dev) {
            return Err(Errno::ENODEV);
        }
        self.opt_mut(id)?.put_opt(SOCKET, DEVICE, dev);
        Ok(0)
    }
    pub fn sys_setsockopt(&mut self, fd: u64, level: u64, name: u64, va: u64, len: u64) -> Res {
        let (id, _) = self.sock(fd)?;
        let (l, n, len) = (same_level(level), name as i32, len as i32);
        let s = self.m.socks.get(id).ok_or(Errno::EBADF)?;
        if len < 0 {
            return Err(Errno::EINVAL);
        }
        if s.family == UNIX && l != SOCKET {
            return Err(Errno::ENOTSUP);
        }
        if !s.has_level(l) {
            return Err(Errno(NOPROTO));
        }
        // Groups of receivers, by address.
        if matches!((l, n), (IP, 35 | 36 | 39 | 40 | 42 | 45..=47) | (IPV6, 20 | 21 | 42 | 45..=47)) {
            return self.group_opt(id, l, n, va, len);
        }
        if l == IP && matches!(rule(s, l, n), No(NOPROTO)) {
            return Err(Errno(NOPROTO));
        }
        // Names, not numbers.
        match (l, n) {
            (SOCKET, 25) => return self.bind_device(id, true, va, len),
            (SOCKET, DEVICE) if len >= 4 => return self.bind_device(id, false, va, len),
            (IP, 32) if s.ty == DGRAM && len >= 4 => return self.group_out(id, va, len),
            (NETLINK_LEVEL, 1 | 2) if len >= 4 => {
                let g = self.get_u32(va)? as i32;
                return self.news_opt(id, n == 1, g);
            }
            (TCP, 13 | 31) if s.ty == STREAM => {
                if len < 1 {
                    return Err(Errno::EINVAL);
                }
                let name: Vec<u8> = self.bytes(va, len.min(15) as usize)?.into_iter().take_while(|&c| c != 0).collect();
                let at = CONGESTION.iter().position(|c| **c == *name).filter(|_| n == 13).ok_or(Errno::ENOENT)?;
                self.opt_mut(id)?.put_opt(l, n, at as i32);
                return Ok(0);
            }
            _ => {}
        }
        // IP takes a single byte for most numbers, and nothing for zero.
        let v = if len >= 4 {
            self.get_u32(va)? as i32
        } else if l == IP && s.family != UNIX && !matches!(n, 5 | 32 | 41 | 48 | 50 | 51 | 35..=47) {
            if len == 0 && matches!(n, 2 | 15 | 19 | 21 | 33 | 34 | 49) {
                return Err(Errno::EINVAL);
            }
            if len == 0 {
                0
            } else {
                self.bytes(va, 1)?[0] as i32
            }
        } else if matches!(l, SOCKET | TCP | UDP | IPV6 | IP) {
            return Err(match rule(self.m.socks.get(id).ok_or(Errno::EBADF)?, l, n) {
                No(NOPROTO) if l == IPV6 => Errno(NOPROTO),
                _ => Errno::EINVAL,
            });
        } else {
            0
        };
        // SO_SNDBUFFORCE and SO_RCVBUFFORCE go beyond a limit that stays all the same.
        self.may_set(self.s(id)?, l, n, v)?;
        let n = if l == SOCKET && matches!(n, 32 | 33) { n - 25 } else { n };
        match (l, n) {
            (SOCKET, 13) => {
                if len < 8 {
                    return Err(Errno::EINVAL);
                }
                let time = self.get_u32(va.wrapping_add(4))? as i32;
                let s = self.opt_mut(id)?;
                s.put_opt(l, n, (v != 0) as i32);
                if v != 0 {
                    s.put_opt(l, LINGER_TIME, time);
                }
                return Ok(0);
            }
            (SOCKET, 20 | 21 | 66 | 67) => {
                if len < 16 {
                    return Err(Errno::EINVAL);
                }
                let (secs, us) = (self.get_u64(va)? as i64, self.get_u64(va.wrapping_add(8))? as i64);
                if !(0..1_000_000).contains(&us) {
                    return Err(Errno(33)); // EDOM
                }
                // Less than nothing means not at all: the least that can be waited.
                let ns = if secs < 0 { 1 } else { (secs as u64).saturating_mul(1_000_000_000).saturating_add(us as u64 * 1000) };
                let s = self.opt_mut(id)?;
                *(if n == 20 || n == 66 { &mut s.rcvtimeo } else { &mut s.sndtimeo }) = ns;
                return Ok(0);
            }
            (SOCKET, 7 | 8) => {
                self.opt_mut(id)?.put_opt(l, n, v);
                if n == 7 {
                    self.m.stir(id); // there may be room now
                }
                return Ok(0);
            }
            (SOCKET, 47) => return if len >= 8 && self.get_u64(va)? == u64::MAX || v == -1 { Ok(0) } else { Err(Errno(NOPROTO)) },
            // No options of the IP header: that is how it is.
            (IP, 4) => return if len == 0 { Ok(0) } else { Err(Errno(NOPROTO)) },
            _ => {}
        }
        let s = self.m.socks.get(id).ok_or(Errno::EBADF)?;
        let v = match rule(s, l, n) {
            Flag(_) => (v != 0) as i32,
            // -1 is the default for these.
            Num(lo, hi, _) if v == -1 && lo <= hi && matches!((l, n), (IP, 2 | 33) | (IPV6, 16 | 18 | 67)) => {
                self.opt_mut(id)?.opts.retain(|o| (o.0, o.1) != (l, n));
                return Ok(0);
            }
            Num(..) if (l, n) == (SOCKET, RCVLOWAT) => {
                if v < 0 {
                    i32::MAX
                } else {
                    v.max(1)
                }
            }
            // Harmless, and too small or too large is made to fit.
            Num(..) if (l, n) == (SOCKET, 14) => 0,
            // SO_PEEK_OFF: every other number would have to do something. TCP_FASTOPEN is for listeners.
            Num(..) if (l, n) == (SOCKET, 42) && v >= 0 => return Err(Errno::ENOTSUP),
            Num(..) if (l, n) == (SOCKET, 83) && v != 1 => return Err(Errno(NOPROTO)),
            Num(..) if (l, n) == (TCP, 23) && !s.closed() && !s.listening => return Err(Errno::EINVAL),
            Num(lo, hi, _) if (l, n) == (IPV6, 17) && !(lo..=hi).contains(&v) => return Err(Errno::ENODEV),
            Num(lo, hi, _) if !(lo..=hi).contains(&v) && (l, n) != (TCP, 2) && (l, n) != (IP, 1) => return Err(Errno::EINVAL),
            Num(lo, hi, _) if (l, n) == (TCP, 2) => {
                if v != 0 && !(lo..=hi).contains(&v) {
                    return Err(Errno::EINVAL);
                }
                if v == 0 {
                    self.opt_mut(id)?.opts.retain(|o| (o.0, o.1) != (l, n));
                    return Ok(0);
                }
                v
            }
            Num(..) => match (l, n) {
                // TCP keeps the bits for congestion to itself.
                (IP, 1) => {
                    if s.ty == STREAM {
                        v & 0xfc
                    } else {
                        v & 0xff
                    }
                }
                (SOCKET, 74) => (v != 0) as i32,
                (TCP, 8) => {
                    if v < 0 {
                        -1
                    } else if v == 0 {
                        60
                    } else {
                        v.min(120)
                    }
                }
                (TCP, 9) => defer(v),
                (TCP, 10) => {
                    if v == 0 {
                        0
                    } else {
                        v.max(1152)
                    }
                }
                (TCP, 17) => 0,
                (TCP, 23) => v.min(4096),
                _ => v,
            },
            Off(_) if v == 0 => return Ok(0),
            Off(e) | No(e) => return Err(Errno(e)),
            Read(_) => return Err(Errno(NOPROTO)),
        };
        if (l, n) == (IPV6, 26) && s.local != Addr::None {
            return Err(Errno::EINVAL);
        }
        let s = self.opt_mut(id)?;
        if l == SOCKET && STAMPS.contains(&n) {
            s.put_opt(l, 29, if v != 0 { n } else { 0 });
            return Ok(0);
        }
        s.put_opt(l, n, v);
        if v == 0 && matches!((l, n), (IP, IP_RECVERR) | (IPV6, IPV6_RECVERR)) {
            s.errs.clear();
        }
        let stream = s.family != UNIX && s.ty == STREAM;
        if v == 0 && (l, n) == (UDP, UDP_CORK) {
            self.uncork(id)?;
        }
        if (l, n) == (SOCKET, RCVLOWAT) && stream {
            self.m.stir(id);
        }
        Ok(0)
    }
    fn opt_mut(&mut self, id: u32) -> Result<&mut Sock, Errno> {
        self.m.socks.get_mut(id).ok_or(Errno::EBADF)
    }
    pub fn bytes(&mut self, va: u64, n: usize) -> Result<Vec<u8>, Errno> {
        let mut b = vec![0; n];
        self.get(va, &mut b)?;
        Ok(b)
    }
    pub fn sys_getsockopt(&mut self, fd: u64, level: u64, name: u64, va: u64, lenp: u64) -> Res {
        let (id, _) = self.sock(fd)?;
        let (l, n) = (same_level(level), name as i32);
        let s = self.m.socks.get(id).ok_or(Errno::EBADF)?;
        if !s.has_level(l) {
            return Err(Errno::ENOTSUP);
        }
        let room = self.get_u32(lenp)? as i32;
        if room < 0 || l == NETLINK_LEVEL && room < 4 && n != 9 {
            return Err(Errno::EINVAL);
        }
        let s = self.m.socks.get(id).ok_or(Errno::EBADF)?;
        let tcp = s.family != UNIX && s.ty == STREAM;
        let v: Vec<u8> = match (l, n) {
            (SOCKET, 4) => {
                let e = std::mem::take(&mut self.opt_mut(id)?.err);
                int(e)
            }
            // What is given, not what was asked. A stream whose buffer size was set explicitly holds up to that size,
            // charged to the machine's memory; one at the default holds `buf_cap`. A message socket of AF_UNIX holds no
            // more than its own limit. Linux too tells the size it set, not the one asked for.
            (SOCKET, 7) => {
                let set = if tcp && s.opt(l, n).is_none() { 16384 } else { s.sndbuf() };
                let given = if s.ty == STREAM {
                    if s.opt(l, n).is_some() {
                        s.sndbuf()
                    } else {
                        self.m.buf_cap()
                    }
                } else if s.family == UNIX {
                    self.m.unix_sndbuf(s)
                } else {
                    set
                };
                int(set.min(given) as i32)
            }
            (SOCKET, 8) => int(if tcp && s.opt(l, n).is_none() { 131072 } else { s.rcvbuf() as i32 }),
            (SOCKET, 13) => [int(s.opt(1, 13).unwrap_or(0)), int(s.opt(1, LINGER_TIME).unwrap_or(0))].concat(),
            (SOCKET, 16 | 34) if matches!(s.family, INET | INET6) => return Err(Errno::ENOTSUP),
            (SOCKET, 17) => self.cred_seen(s.peer_cred).iter().flat_map(|v| v.to_le_bytes()).collect(),
            (SOCKET, 20 | 21 | 66 | 67) => {
                let t = if n == 20 || n == 66 { s.rcvtimeo } else { s.sndtimeo };
                [t / 1_000_000_000, t % 1_000_000_000 / 1000].iter().flat_map(|v| v.to_le_bytes()).collect()
            }
            (SOCKET, 25) if s.dev() != 0 => {
                if room < 16 {
                    return Err(Errno::EINVAL);
                }
                if s.dev() == LO {
                    b"lo\0".to_vec()
                } else {
                    b"eth0\0".to_vec()
                }
            }
            // Neither a device nor a filter.
            (SOCKET, 25 | 26) => vec![],
            (SOCKET, DEVICE) => int(s.dev()),
            (SOCKET, 28) if s.family == NETLINK => return Err(Errno::EINVAL),
            (SOCKET, 28) => {
                if s.remote == Addr::None || s.closed() && tcp {
                    return Err(Errno::ENOTCONN);
                }
                let b = Self::addr_bytes(&s.remote, s.family);
                if b.len() < room as usize {
                    return Err(Errno::EINVAL);
                }
                b
            }
            (SOCKET, 37 | 65) => vec![0; 8],
            (SOCKET, 42) if s.family == NETLINK => return Err(Errno::ENOTSUP),
            (SOCKET, 47) => vec![0xff; 8],
            (SOCKET, 55) => {
                let used = s.rx.len() + s.rq_bytes;
                let (rcv, snd) = if tcp { (131072, 16384) } else { (s.rcvbuf(), s.sndbuf()) };
                [used, rcv, s.wmem, snd, 0, 0, 0, 0, 0].iter().flat_map(|v| (*v as u32).to_le_bytes()).collect()
            }
            (SOCKET, 57) => {
                if room < 8 {
                    return Err(Errno::EINVAL);
                }
                s.serial.to_le_bytes().to_vec()
            }
            // IP_OPTIONS: none, which is no bytes, not four. sshd hangs up on a client with options.
            (IP, 4) => vec![],
            (IP, 9) if tcp => vec![],
            (IP, 14) | (IPV6, 24) => {
                let Addr::Inet(a) = s.remote else { return Err(Errno::ENOTCONN) };
                if tcp && s.closed() {
                    return Err(Errno::ENOTCONN);
                }
                int(if self.here(s.net, plain(a.ip())) { 65535 } else { 1500 })
            }
            // TCP_INFO: the state is what programs look at.
            (TCP, 11) => {
                let mut b = vec![0u8; 104];
                b[0] = match s.peer {
                    Peer::Dialing(_) => 2,
                    _ if s.listening => 10,
                    _ if s.closed() => 7,
                    _ if s.eof => 8,
                    _ if s.wr_shut => 5,
                    _ => 1,
                };
                b
            }
            (TCP, 13) => {
                let mut b = CONGESTION[s.opt(l, n).unwrap_or(0) as usize & 1].to_vec();
                b.resize(16, 0);
                b
            }
            (NETLINK_LEVEL, 9) => {
                let n = self.news_list(id, va, room)?;
                self.put_u32(lenp, n)?;
                return Ok(0);
            }
            // To be set only.
            (NETLINK_LEVEL, 1 | 2) | (SOCKET, 70) => return Err(Errno(NOPROTO)),
            // No protocol above TCP is in the kernel.
            (TCP, 31) => vec![],
            _ => int(s.shown(l, n)?),
        };
        // IP gives a byte to who has no room for more.
        let n =
            if l == IP && v.len() == 4 && n != 32 && (1..4).contains(&room) && v[1..] == [0; 3] { 1 } else { (room as usize).min(v.len()) };
        self.put(va, &v[..n])?;
        self.put_u32(lenp, n as u32)?;
        Ok(0)
    }
}
