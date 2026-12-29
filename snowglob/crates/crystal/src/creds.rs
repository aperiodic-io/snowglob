//! Who a process is: its ids and capabilities, as one value that is replaced and never changed, as Linux's `struct cred`.
//! The fields are private and every change is a function from the old value to a new one, so the rules are all here and a
//! proof that no change gains a right Linux would not give has one place to look. What a change does to anything else of
//! the process (dumpable, the signal at the parent's death) is the caller's, decided from the old value and the new one.
//! The plan for moving this from `Proc` to the thread is `docs/lab/arch-conformance-creds.md`.
use crate::caps::Caps;
use crate::codec;
use snowglob_fs::{cap, Cred, Errno, IdMap};
use std::sync::Arc;

/// Not an id: "leave this one as it is".
const KEEP: Option<u32> = None;
/// The capabilities about files, which go and come with the file system user 0.
const FILES: u64 = 0x1_0800_021f;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Creds {
    /// The effective ids, the groups, the effective capabilities and the user namespace: what files and sockets ask for.
    eff: Cred,
    /// Real and saved ids.
    ruid: u32,
    rgid: u32,
    suid: u32,
    sgid: u32,
    /// The file system ids, when setfsuid or setfsgid made them differ from the effective ones.
    fs: Option<(u32, u32)>,
    caps: Caps,
    no_new_privs: bool,
}
codec!(struct Creds { eff, ruid, rgid, suid, sgid, fs, caps, no_new_privs });

impl Creds {
    /// Of a program the host starts: `eff` as exec made it, real and saved ids as the host gave them.
    pub fn new(eff: Cred, caps: Caps, ids: (u32, u32)) -> Creds {
        Creds { eff, ruid: ids.0, rgid: ids.1, suid: ids.0, sgid: ids.1, fs: None, caps, no_new_privs: false }
    }
    /// The effective ids, groups and capabilities: what is asked for.
    pub fn cred(&self) -> &Cred {
        &self.eff
    }
    pub fn ruid(&self) -> u32 {
        self.ruid
    }
    pub fn rgid(&self) -> u32 {
        self.rgid
    }
    pub fn suid(&self) -> u32 {
        self.suid
    }
    pub fn sgid(&self) -> u32 {
        self.sgid
    }
    pub fn caps(&self) -> &Caps {
        &self.caps
    }
    /// Real, effective and saved, of the user or of the group.
    pub fn ids(&self, group: bool) -> [u32; 3] {
        if group {
            [self.rgid, self.eff.gid, self.sgid]
        } else {
            [self.ruid, self.eff.uid, self.suid]
        }
    }
    /// The file system user and group.
    pub fn fs(&self) -> (u32, u32) {
        self.fs.unwrap_or((self.eff.uid, self.eff.gid))
    }
    pub fn no_new_privs(&self) -> bool {
        self.no_new_privs
    }
    fn may_change(&self, group: bool) -> bool {
        self.eff.has(if group { cap::SETGID } else { cap::SETUID })
    }

    /// The three ids of one kind to these, checked against what may be taken; `root` is the user 0 of the namespace.
    fn set_ids(&self, group: bool, r: Option<u32>, e: Option<u32>, s: Option<u32>, root: u32) -> Result<Creds, Errno> {
        let have = self.ids(group);
        if !self.may_change(group) && [r, e, s].iter().flatten().any(|v| !have.contains(v)) {
            return Err(Errno::EPERM);
        }
        let mut n = self.clone();
        let ids = if group { (&mut n.rgid, &mut n.eff.gid, &mut n.sgid) } else { (&mut n.ruid, &mut n.eff.uid, &mut n.suid) };
        *ids.0 = r.unwrap_or(*ids.0);
        *ids.1 = e.unwrap_or(*ids.1);
        *ids.2 = s.unwrap_or(*ids.2);
        // The file system id follows the effective one.
        if let Some((u, g)) = n.fs {
            let now = if group { (u, n.eff.gid) } else { (n.eff.uid, g) };
            n.fs = Some(now).filter(|f| *f != (n.eff.uid, n.eff.gid));
        }
        if !group {
            n.user_ids_changed(have, root);
        }
        Ok(n)
    }
    /// What becoming or ceasing to be root does to the capabilities.
    fn user_ids_changed(&mut self, old: [u32; 3], root: u32) {
        let new = self.ids(false);
        if old.contains(&root) && !new.contains(&root) {
            if !self.caps.keep {
                self.caps.permitted = 0;
                self.eff.caps = 0;
            }
            self.caps.ambient = 0;
        }
        if old[1] == root && new[1] != root {
            self.eff.caps = 0;
        } else if old[1] != root && new[1] == root {
            self.eff.caps = self.caps.permitted;
        }
    }
    /// setuid and setgid: all three for who may change them, else only the effective one, to the real or the saved one.
    pub fn set_id(&self, group: bool, id: u32, root: u32) -> Result<Creds, Errno> {
        if self.may_change(group) {
            return self.set_ids(group, Some(id), Some(id), Some(id), root);
        }
        // Only to the real or the saved one, not even to the effective one it has.
        let [r, _, s] = self.ids(group);
        if id != r && id != s {
            return Err(Errno::EPERM);
        }
        self.set_ids(group, KEEP, Some(id), KEEP, root)
    }
    /// setreuid and setregid.
    pub fn set_re(&self, group: bool, r: Option<u32>, e: Option<u32>, root: u32) -> Result<Creds, Errno> {
        let [old_r, old_e, _] = self.ids(group);
        let saved = if r.is_some() || e.is_some_and(|v| v != old_r) { Some(e.unwrap_or(old_e)) } else { KEEP };
        // The real one can become the effective one, but not the saved one.
        if !self.may_change(group) && r.is_some_and(|r| r != old_r && r != old_e) {
            return Err(Errno::EPERM);
        }
        self.set_ids(group, r, e, saved, root)
    }
    /// setresuid and setresgid. `None`: nothing to change, and Linux then does nothing at all, so the file system id
    /// keeps what setfsuid gave it.
    pub fn set_res(&self, group: bool, [r, e, s]: [Option<u32>; 3], root: u32) -> Result<Option<Creds>, Errno> {
        let [now_r, now_e, now_s] = self.ids(group);
        let fs = if group { self.fs().1 } else { self.fs().0 };
        if r.is_none_or(|r| r == now_r) && e.is_none_or(|e| e == now_e && e == fs) && s.is_none_or(|s| s == now_s) {
            return Ok(None);
        }
        self.set_ids(group, r, e, s, root).map(Some)
    }
    /// setfsuid and setfsgid. `None`: refused, or nothing to change; there is no error.
    pub fn set_fs(&self, group: bool, id: u32, root: Option<u32>) -> Option<Creds> {
        let (u, g) = self.fs();
        let old = if group { g } else { u };
        if id == u32::MAX || id == old || !(self.ids(group).contains(&id) || self.may_change(group)) {
            return None;
        }
        let mut n = self.clone();
        let new = if group { (u, id) } else { (id, g) };
        n.fs = Some(new).filter(|f| *f != (n.eff.uid, n.eff.gid));
        if !group && Some(old) == root {
            n.eff.caps &= !FILES;
        } else if !group && Some(id) == root {
            n.eff.caps |= n.caps.permitted & FILES;
        }
        Some(n)
    }
    /// setgroups, after the caller was found allowed to.
    pub fn with_groups(&self, groups: Arc<[u32]>) -> Creds {
        let mut n = self.clone();
        n.eff.groups = groups;
        n
    }
    /// capset on oneself.
    pub fn capset(&self, eff: u64, perm: u64, inh: u64) -> Result<Creds, Errno> {
        let c = self.caps;
        let ok = (self.eff.has(cap::SETPCAP) || inh & !(c.inheritable | c.permitted) == 0)
            && inh & !(c.inheritable | c.bounding) == 0
            && perm & !c.permitted == 0
            && eff & !perm == 0;
        if !ok {
            return Err(Errno::EPERM);
        }
        let mut n = self.clone();
        n.eff.caps = eff;
        (n.caps.permitted, n.caps.inheritable) = (perm, inh);
        n.caps.ambient &= perm & inh;
        Ok(n)
    }
    /// PR_CAPBSET_DROP, of a capability that exists.
    pub fn drop_bounding(&self, c: u32) -> Result<Creds, Errno> {
        if !self.eff.has(cap::SETPCAP) {
            return Err(Errno::EPERM);
        }
        let mut n = self.clone();
        n.caps.bounding &= !(1 << c);
        Ok(n)
    }
    /// PR_CAP_AMBIENT: raise (2), lower (3) or clear (4).
    pub fn ambient(&self, op: u64, c: u64) -> Result<Creds, Errno> {
        let mut n = self.clone();
        let a = &mut n.caps;
        match op {
            2 if a.no_raise & 1 != 0 => return Err(Errno::EPERM),
            2 if (a.permitted & a.inheritable) >> c & 1 == 0 => return Err(Errno::EPERM),
            2 => a.ambient |= 1 << c,
            3 => a.ambient &= !(1 << c),
            4 => a.ambient = 0,
            _ => return Err(Errno::EINVAL),
        }
        Ok(n)
    }
    /// PR_SET_KEEPCAPS.
    pub fn keep_caps(&self, keep: bool) -> Creds {
        let mut n = self.clone();
        n.caps.keep = keep;
        n
    }
    /// PR_SET_SECUREBITS, after the caller was found allowed to change them: the two there are.
    pub fn securebits(&self, keep: bool, no_raise: u8) -> Creds {
        let mut n = self.clone();
        (n.caps.keep, n.caps.no_raise) = (keep, no_raise);
        n
    }
    /// PR_SET_NO_NEW_PRIVS. Nothing takes it away again.
    pub fn no_more_privs(&self) -> Creds {
        Creds { no_new_privs: true, ..self.clone() }
    }
    /// What `after_exec` found: saved and file system ids are the effective ones again.
    pub fn execed(&self, eff: Cred, caps: Caps) -> Creds {
        let (suid, sgid) = (eff.uid, eff.gid);
        Creds { eff, caps, suid, sgid, fs: None, ..self.clone() }
    }
    /// What access(2) asks about: the real ids, for files too, and as capabilities all that are permitted for the root
    /// of the namespace and none for anyone else. `None`: that is what there is.
    pub fn for_access(&self, root: u32) -> Option<Creds> {
        let caps = if self.ruid == root { self.caps.permitted } else { 0 };
        if self.fs.is_none() && (self.eff.uid, self.eff.gid, self.eff.caps) == (self.ruid, self.rgid, caps) {
            return None;
        }
        let mut n = self.clone();
        (n.eff.uid, n.eff.gid, n.eff.caps, n.fs) = (self.ruid, self.rgid, caps, None);
        Some(n)
    }
    /// In a user namespace just made or entered: its ids, and every capability there.
    pub fn in_user_ns(&self, ns: u32, map: Arc<IdMap>) -> Creds {
        let mut n = self.clone();
        (n.eff.ns, n.eff.map, n.eff.caps) = (ns, Some(map), cap::ALL);
        n.caps = Caps { permitted: cap::ALL, bounding: cap::ALL, ..Default::default() };
        n
    }
    /// The ids of its namespace have been written.
    pub fn with_map(&self, map: Option<Arc<IdMap>>) -> Creds {
        let mut n = self.clone();
        n.eff.map = map;
        n
    }
}
