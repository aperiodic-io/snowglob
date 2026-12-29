//! How what comes from elsewhere is stored: a trait can be implemented only beside itself or beside the type.
use std::net::SocketAddr;
use std::sync::Arc;

use crate::Regs;
use snowglob_fs::{Cred, IdMap};

use crate::util::{Codec, R, W};

impl Codec for SocketAddr {
    fn enc(&self, w: &mut W) {
        match self {
            SocketAddr::V4(a) => (4u8, a.ip().octets(), a.port()).enc(w),
            SocketAddr::V6(a) => (6u8, a.ip().octets(), a.port()).enc(w),
        }
    }
    fn dec(r: &mut R) -> Option<Self> {
        Some(match u8::dec(r)? {
            4 => {
                let (ip, p): ([u8; 4], u16) = Codec::dec(r)?;
                (ip, p).into()
            }
            6 => {
                let (ip, p): ([u8; 16], u16) = Codec::dec(r)?;
                (ip, p).into()
            }
            _ => return None,
        })
    }
}
impl Codec for Regs {
    fn enc(&self, w: &mut W) {
        (self.x, (self.f, self.pc, self.fcsr)).enc(w)
    }
    fn dec(r: &mut R) -> Option<Self> {
        let (mut x, (f, pc, fcsr)): ([u64; 32], _) = Codec::dec(r)?;
        x[0] = 0;
        // The frame of another processor model may not fit this one.
        #[cfg(feature = "native")]
        if fcsr != crate::native::fp_size() {
            return None;
        }
        Some(Regs { x, f, pc, fcsr })
    }
}
impl Codec for Cred {
    fn enc(&self, w: &mut W) {
        (self.uid, self.gid, (self.groups.clone(), self.caps)).enc(w);
        self.ns.enc(w);
        self.map.is_some().enc(w);
        if let Some(m) = &self.map {
            m.enc(w);
        }
    }
    fn dec(r: &mut R) -> Option<Self> {
        let (uid, gid, (groups, caps)): (_, _, (_, u64)) = Codec::dec(r)?;
        let ns = u32::dec(r)?;
        let map = if bool::dec(r)? { Some(Arc::new(Codec::dec(r)?)) } else { None };
        (map.is_some() == (ns != 0)).then_some(Cred { uid, gid, groups, caps: caps & snowglob_fs::cap::ALL, ns, map })
    }
}
impl Codec for IdMap {
    fn enc(&self, w: &mut W) {
        (self.uid.clone(), self.gid.clone()).enc(w)
    }
    fn dec(r: &mut R) -> Option<Self> {
        let (uid, gid) = Codec::dec(r)?;
        Some(IdMap { uid, gid })
    }
}
