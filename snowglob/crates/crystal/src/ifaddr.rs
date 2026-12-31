//! The IPv4 addresses of lo in a network of the machine's own, as Linux keeps them (`net/ipv4/devinet.c`). The first network's
//! are fixed, with the host's connection, and are not stored.
use crate::net::GUEST_IP;
use crate::nspace::NetNs;
use snowglob_fs::Errno;
use std::net::Ipv4Addr;
use std::sync::Arc;

/// Of one network. Linux has no limit.
const MOST: usize = 64;
/// The longest name of a device or label: `IFNAMSIZ` less its 0.
pub const NAME: usize = 15;
const LOOPBACK: [u8; 4] = [127, 0, 0, 1];

/// One address as it is shown.
pub struct IfAddr<'a> {
    pub label: &'a [u8],
    pub ip: [u8; 4],
    /// The length of the prefix.
    pub bits: u8,
    /// The number of the device.
    pub index: u32,
    /// Another one of the same subnet was there first.
    pub secondary: bool,
}

/// The length of the prefix that an address gets, from its class. None for one that we give no device: network 0 and the broadcast
/// address (Linux takes these), and multicast (Linux refuses it too).
fn prefix(a: [u8; 4]) -> Option<u8> {
    match a[0] {
        0 => None,
        1..=127 => Some(8),
        128..=191 => Some(16),
        192..=223 => Some(24),
        224..=239 => None,
        _ => (a != [255; 4]).then_some(32),
    }
}
/// Is `a` in the subnet of `of`?
fn within(of: [u8; 4], a: [u8; 4]) -> bool {
    let n = prefix(of).map_or(4, |b| b as usize / 8);
    of[..n] == a[..n]
}
/// Loopback addresses have scope host, which stands before the others.
fn host(a: [u8; 4]) -> bool {
    a[0] == 127
}

impl NetNs {
    fn secondary(&self, i: usize) -> bool {
        self.addrs[..i].iter().any(|e| within(e.1, self.addrs[i].1))
    }
    /// The first address of the subnet that `a` is in: all of it is this machine's on lo, and what goes there comes from that one.
    pub fn source_on_lo(&self, a: Ipv4Addr) -> Option<Ipv4Addr> {
        self.addrs.iter().find(|e| within(e.1, a.octets())).map(|e| e.1.into())
    }
    /// Is `a` one of this machine's in this network of its own? Loopback is one as long as no address was ever given.
    /// Linux does so also after the last one is taken away, and before lo was ever up.
    pub fn holds(&self, a: Ipv4Addr) -> bool {
        self.source_on_lo(a).is_some() || !self.given && a.is_loopback()
    }
    /// The addresses of network namespace `net`, in the order in which Linux lists them.
    pub fn ifaddrs(&self, net: u32) -> Vec<IfAddr<'_>> {
        let fixed = |label: &'static [u8], ip, bits, index| IfAddr { label, ip, bits, index, secondary: false };
        if net == 0 {
            return vec![fixed(b"lo", LOOPBACK, 8, 1), fixed(b"eth0", GUEST_IP.octets(), 24, 2)];
        }
        self.addrs
            .iter()
            .enumerate()
            .map(|(i, (label, ip))| IfAddr { label, ip: *ip, bits: prefix(*ip).unwrap_or(32), index: 1, secondary: self.secondary(i) })
            .collect()
    }
    fn add(&mut self, label: &[u8], a: [u8; 4]) -> Result<(), Errno> {
        if self.addrs.iter().any(|e| e.1 == a) {
            return Err(Errno::EEXIST);
        }
        if self.addrs.len() >= MOST {
            return Err(Errno(105)); // ENOBUFS
        }
        // A second one of a subnet goes to the end; a first one behind the last first one whose scope is as narrow.
        let at = if self.addrs.iter().any(|e| within(e.1, a)) {
            self.addrs.len()
        } else {
            (0..self.addrs.len()).rev().find(|&i| !self.secondary(i) && host(self.addrs[i].1) >= host(a)).map_or(0, |i| i + 1)
        };
        self.addrs.insert(at, (Arc::from(label), a));
        self.given = true;
        Ok(())
    }
    /// Takes away one address; with the first of a subnet go the others of it.
    fn remove(&mut self, i: usize) {
        let gone = self.addrs[i].1;
        if self.secondary(i) {
            self.addrs.remove(i);
        } else {
            self.addrs.retain(|e| !within(gone, e.1));
        }
    }
    /// `SIOCSIFADDR`: the address of the name becomes `a`; 0.0.0.0 takes it away.
    pub fn set_addr(&mut self, label: &[u8], a: [u8; 4]) -> Result<(), Errno> {
        if a != [0; 4] && prefix(a).is_none() {
            return Err(Errno::EINVAL);
        }
        if let Some(i) = self.addrs.iter().position(|e| e.0.as_ref() == label) {
            if self.addrs[i].1 == a {
                return Ok(());
            }
            self.remove(i);
        }
        if a == [0; 4] {
            return Ok(());
        }
        self.add(label, a)
    }
    /// A label taken down is gone.
    pub fn remove_label(&mut self, label: &[u8]) -> Result<(), Errno> {
        let i = self.addrs.iter().position(|e| e.0.as_ref() == label).ok_or(Errno(99))?; // EADDRNOTAVAIL
        self.remove(i);
        Ok(())
    }
    /// 127.0.0.1 on lo, which is also what `ip addr add` asks for.
    pub fn add_loopback(&mut self) -> Result<(), Errno> {
        self.add(b"lo", LOOPBACK)
    }
    /// lo goes up or down. Coming up it gets 127.0.0.1, if it hasn't it.
    pub fn set_up(&mut self, up: bool) {
        if up && !self.up {
            // It is there already, or there are too many.
            let _ = self.add_loopback();
        }
        self.up = up;
    }
    /// What no running kernel can have made is refused.
    pub fn sane(&self, net: u32) -> bool {
        let named = |l: &[u8]| l.len() <= NAME && !l.contains(&0) && (l == b"lo" || l.starts_with(b"lo:"));
        self.addrs.len() <= if net == 0 { 0 } else { MOST }
            && (self.addrs.is_empty() || self.given)
            && self
                .addrs
                .iter()
                .enumerate()
                .all(|(i, e)| named(&e.0) && prefix(e.1).is_some() && !self.addrs[..i].iter().any(|o| o.1 == e.1))
    }
}
