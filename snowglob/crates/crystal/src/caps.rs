//! Capabilities: Linux's rules for who may do what, per process (Linux keeps them per thread; libc changes ids for all threads anyway).
//! The effective set lives in `Cred`, where the filesystem needs it; the others here. User namespaces are in `nspace`. There are no
//! file capabilities. Of the securebits only KEEP_CAPS exists; the others are refused.
use crate::kern::*;
use snowglob_fs::{cap, Cred, Errno};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Caps {
    pub permitted: u64,
    pub inheritable: u64,
    pub bounding: u64,
    pub ambient: u64,
    /// PR_SET_KEEPCAPS, until the next exec.
    pub keep: bool,
    /// Securebits 6 and 7: no new ambient capabilities, and that for good.
    pub no_raise: u8,
}
impl Caps {
    /// For a process started by the host: everything for root, nothing for others.
    pub fn new(cred: &Cred) -> Caps {
        Caps { permitted: cred.caps, bounding: cap::ALL, ..Default::default() }
    }
}

/// Who a process is after exec. `secure` is for AT_SECURE.
pub struct NewCred {
    pub cred: Cred,
    pub caps: Caps,
    pub secure: bool,
}
/// `root` is the user 0 of the namespace, `u32::MAX` if there is none.
/// Linux's `cap_bprm_creds_from_file` (6.18) for files without capabilities. `setid`: owner and group of a set-id file, `fgid`: the group for files.
pub fn after_exec(
    old: &Cred,
    caps: Caps,
    real: (u32, u32),
    setid: (Option<u32>, Option<u32>),
    no_new_privs: bool,
    root: u32,
    fgid: u32,
) -> NewCred {
    let setid = if no_new_privs { (None, None) } else { setid };
    let mut cred = Cred { uid: setid.0.unwrap_or(old.uid), gid: setid.1.unwrap_or(old.gid), ..old.clone() };
    let mut c = Caps { keep: false, ..caps };
    let as_root = cred.uid == root;
    c.permitted = if as_root || real.0 == root { caps.bounding | caps.inheritable } else { 0 };
    // Its groups are those for files, as in Linux's `in_group_p`.
    let changed = cred.uid != old.uid || cred.gid != fgid && !old.groups.contains(&cred.gid);
    if no_new_privs && c.permitted & !caps.permitted != 0 {
        (cred.uid, cred.gid) = real;
        c.permitted &= caps.permitted;
    }
    if changed {
        c.ambient = 0;
    }
    c.permitted |= c.ambient;
    cred.caps = if as_root { c.permitted } else { c.ambient };
    let secure = changed || (cred.uid, cred.gid) != real || (real.0 != root && (as_root || c.permitted & !c.ambient != 0));
    NewCred { cred, caps: c, secure }
}

impl K<'_> {
    pub fn capable(&self, c: u32) -> bool {
        self.creds().cred().has(c)
    }
    pub fn need(&self, c: u32) -> Result<(), Errno> {
        if self.capable(c) {
            Ok(())
        } else {
            Err(Errno::EPERM)
        }
    }
    /// The header of capget and capset: number of words, and the thread asked about.
    fn cap_header(&mut self, hdr: u64) -> Result<Option<(u64, u32)>, Errno> {
        let words = match self.get_u32(hdr)? {
            0x1998_0330 => 1,
            0x2007_1026 | 0x2008_0522 => 2,
            _ => {
                self.put_u32(hdr, 0x2008_0522)?;
                return Ok(None);
            }
        };
        Ok(Some((words, self.get_u32(hdr.wrapping_add(4))?)))
    }
    pub fn sys_capget(&mut self, hdr: u64, data: u64) -> Res {
        let Some((words, tid)) = self.cap_header(hdr)? else { return if data == 0 { Ok(0) } else { Err(Errno::EINVAL) } };
        // Asked for the version alone: whose sets they are is not looked at.
        if data == 0 {
            return Ok(0);
        }
        if tid as i32 <= -1 {
            return Err(Errno::EINVAL);
        }
        let tid = if tid == 0 { self.m.cur } else { self.rp(tid)? };
        let p = &self.m.tasks.get(tid).ok_or(Errno::ESRCH)?.creds;
        let sets = [p.cred().caps, p.caps().permitted, p.caps().inheritable];
        if data != 0 {
            for i in 0..words {
                for (k, x) in sets.iter().enumerate() {
                    self.put_u32(data.wrapping_add(i * 12 + k as u64 * 4), (x >> (32 * i)) as u32)?;
                }
            }
        }
        Ok(0)
    }
    pub fn sys_capset(&mut self, hdr: u64, data: u64) -> Res {
        let Some((words, tid)) = self.cap_header(hdr)? else { return Err(Errno::EINVAL) };
        if tid != 0 && self.rp(tid) != Ok(self.m.cur) {
            return Err(Errno::EPERM);
        }
        let mut sets = [0u64; 3];
        for i in 0..words {
            for (k, x) in sets.iter_mut().enumerate() {
                *x |= (self.get_u32(data.wrapping_add(i * 12 + k as u64 * 4))? as u64) << (32 * i);
            }
        }
        let [eff, perm, inh] = sets.map(|s| s & cap::ALL);
        let new = self.creds().capset(eff, perm, inh)?;
        // The control of a test (PK_CAPSKEPT=1): what a program dropped stays in force, as before.
        if snowglob_flurry::mem::switch("PK_CAPSKEPT").is_ok() {
            return Ok(0);
        }
        self.change_creds(new);
        Ok(0)
    }
    /// PR_CAPBSET_READ, PR_CAPBSET_DROP.
    pub fn bounding(&mut self, drop: bool, c: u64) -> Res {
        if drop {
            self.need(cap::SETPCAP)?;
        }
        if c > cap::LAST as u64 {
            return Err(Errno::EINVAL);
        }
        if drop {
            let new = self.creds().drop_bounding(c as u32)?;
            self.change_creds(new);
            return Ok(0);
        }
        Ok(self.creds().caps().bounding >> c & 1)
    }
    /// PR_CAP_AMBIENT.
    pub fn ambient(&mut self, op: u64, c: u64, rest: [u64; 2]) -> Res {
        if rest != [0, 0] || (op == 4 && c != 0) || (op != 4 && c > cap::LAST as u64) {
            return Err(Errno::EINVAL);
        }
        if op == 1 {
            return Ok(self.creds().caps().ambient >> c & 1);
        }
        let new = self.creds().ambient(op, c)?;
        self.change_creds(new);
        Ok(0)
    }
}
