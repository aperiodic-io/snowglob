use std::sync::Arc;

/// Inode number. Never reused within one filesystem lineage.
pub type Ino = u64;

/// Linux errno (positive): crates/seal.
pub use snowglob_seal::errno::Errno;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum Kind {
    Fifo = 1,
    Char = 2,
    Dir = 4,
    Block = 6,
    File = 8,
    Symlink = 10,
    Sock = 12,
}
impl Kind {
    /// `DT_*` value for getdents.
    pub fn dt(self) -> u8 {
        self as u8
    }
    /// `S_IF*` bits.
    pub fn s_if(self) -> u32 {
        (self as u32) << 12
    }
    pub fn from_dt(d: u8) -> Option<Kind> {
        Some(match d {
            1 => Kind::Fifo,
            2 => Kind::Char,
            4 => Kind::Dir,
            6 => Kind::Block,
            8 => Kind::File,
            10 => Kind::Symlink,
            12 => Kind::Sock,
            _ => return None,
        })
    }
    pub fn from_mode(m: u32) -> Option<Kind> {
        Kind::from_dt((m >> 12 & 15) as u8)
    }
}

/// Times are nanoseconds since the epoch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stat {
    pub ino: Ino,
    pub kind: Kind,
    /// Permission bits only (`0o7777`). See [`Stat::st_mode`].
    pub mode: u32,
    pub nlink: u32,
    pub uid: u32,
    pub gid: u32,
    pub rdev: u64,
    pub size: u64,
    /// Allocated 4 KiB pages (`st_blocks` is this times 8).
    pub pages: u64,
    pub atime: i64,
    pub mtime: i64,
    pub ctime: i64,
}
impl Stat {
    pub fn st_mode(&self) -> u32 {
        self.mode | self.kind.s_if()
    }
}

/// Capabilities by number, as in Linux. Only those that some check here asks for.
pub mod cap {
    pub const CHOWN: u32 = 0;
    pub const DAC_OVERRIDE: u32 = 1;
    pub const DAC_READ_SEARCH: u32 = 2;
    pub const FOWNER: u32 = 3;
    pub const FSETID: u32 = 4;
    pub const KILL: u32 = 5;
    pub const SETGID: u32 = 6;
    pub const SETUID: u32 = 7;
    pub const SETPCAP: u32 = 8;
    pub const IPC_OWNER: u32 = 15;
    pub const NET_ADMIN: u32 = 12;
    pub const SYS_CHROOT: u32 = 18;
    pub const SYS_PTRACE: u32 = 19;
    pub const SYS_ADMIN: u32 = 21;
    pub const SYS_NICE: u32 = 23;
    pub const IPC_LOCK: u32 = 14;
    pub const SYS_RESOURCE: u32 = 24;
    pub const AUDIT_CONTROL: u32 = 30;
    pub const MKNOD: u32 = 27;
    pub const SETFCAP: u32 = 31;
    pub const LAST: u32 = 40;
    pub const ALL: u64 = (1 << (LAST + 1)) - 1;
}

/// Who is asking. The capabilities decide what bypasses permission checks, not `uid == 0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cred {
    pub uid: u32,
    pub gid: u32,
    pub groups: Arc<[u32]>,
    /// Effective capabilities, a bit each. They hold in the user namespace `ns` only.
    pub caps: u64,
    pub ns: u32,
    /// Which ids that namespace has; `None`: all, as in the first one.
    pub map: Option<Arc<IdMap>>,
}
/// Runs of ids of a user namespace: (first inside, first outside, how many). "Outside" is the first namespace, always.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IdMap {
    pub uid: Vec<(u32, u32, u32)>,
    pub gid: Vec<(u32, u32, u32)>,
}
impl IdMap {
    pub fn inside(m: &[(u32, u32, u32)], id: u32) -> Option<u32> {
        m.iter().find(|e| id >= e.1 && id - e.1 < e.2).map(|e| e.0 + (id - e.1))
    }
    pub fn outside(m: &[(u32, u32, u32)], id: u32) -> Option<u32> {
        m.iter().find(|e| id >= e.0 && id - e.0 < e.2).map(|e| e.1 + (id - e.0))
    }
}
impl Cred {
    /// With all capabilities for uid 0 and none for others.
    pub fn new(uid: u32, gid: u32, groups: &[u32]) -> Cred {
        Cred { uid, gid, groups: groups.into(), caps: if uid == 0 { cap::ALL } else { 0 }, ns: 0, map: None }
    }
    /// A capability over the whole machine, not only in a namespace.
    pub fn has_all(&self, c: u32) -> bool {
        self.ns == 0 && self.has(c)
    }
    /// A capability over something of this owner and group: both must exist in the namespace.
    pub fn has_over(&self, c: u32, s: &Stat) -> bool {
        self.has(c) && self.map.as_ref().is_none_or(|m| IdMap::inside(&m.uid, s.uid).is_some() && IdMap::inside(&m.gid, s.gid).is_some())
    }
    /// May act as the owner of this: is it, or has CAP_FOWNER where the owner exists.
    pub fn owns(&self, s: &Stat) -> bool {
        self.uid == s.uid || self.has(cap::FOWNER) && self.map.as_ref().is_none_or(|m| IdMap::inside(&m.uid, s.uid).is_some())
    }
    pub fn has(&self, c: u32) -> bool {
        self.caps >> c & 1 != 0
    }
    pub fn root() -> Cred {
        Cred::new(0, 0, &[])
    }
    pub fn in_group(&self, g: u32) -> bool {
        self.gid == g || self.groups.contains(&g)
    }
}

/// Upper bounds; exceeding them gives `ENOSPC`. Each extra hard link counts as an inode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub bytes: u64,
    pub inodes: u64,
}
impl Default for Limits {
    fn default() -> Limits {
        Limits { bytes: u64::MAX, inodes: u64::MAX }
    }
}
/// What is in use, in the units of [`Limits`]. Pages shared with a template count in full.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub bytes: u64,
    pub inodes: u64,
    /// Files in memory, see [`in_memory`]. They are not part of `bytes`.
    pub memory: u64,
}
/// Files of a tmpfs and those without a name (memfd, shared anonymous memory) count as memory, not as disk. Their inode
/// numbers are even, all others are odd.
pub fn in_memory(ino: Ino) -> bool {
    ino & 1 == 0
}

/// Argument of `utimens`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetTime {
    Omit,
    Now,
    At(i64),
}

/// How an inode differs from an older snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Created,
    Removed,
    /// Metadata, directory entries or data changed. `pages` lists page indices whose contents may
    /// differ (including pages that became holes).
    Modified {
        pages: Vec<u64>,
    },
}

/// `access` masks.
pub const R_OK: u32 = 4;
pub const W_OK: u32 = 2;
pub const X_OK: u32 = 1;
/// `rename` flags.
pub const RENAME_NOREPLACE: u32 = 1;
pub const RENAME_EXCHANGE: u32 = 2;
pub const NAME_MAX: usize = 255;
/// Longest path accepted (Linux `PATH_MAX` counts the NUL).
pub const PATH_MAX: usize = 4095;
pub const MAX_SYMLINKS: u32 = 40;
pub const ROOT: Ino = 1;
