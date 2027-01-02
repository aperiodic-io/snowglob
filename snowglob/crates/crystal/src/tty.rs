//! Terminals: a line discipline, host terminals and pseudo-terminal pairs.
use crate::guest::Reach;
use std::collections::VecDeque;

use snowglob_fs::{cap, Cred, Errno, Ino, Kind, ROOT};

use crate::guest::Iov;
use crate::io::{HUP, RD, WR};
use crate::kern::{Machine, Res, K, MORE};
use crate::signal::*;
use crate::state::*;
use crate::Event;

/// Terminals in a machine, of all its devpts together.
pub const MAX_TTYS: usize = 256;
const ICRNL: u32 = 0o400;
const INLCR: u32 = 0o100;
const IGNCR: u32 = 0o200;
const OPOST: u32 = 1;
const ONLCR: u32 = 4;
const OCRNL: u32 = 8;
const ISIG: u32 = 1;
const ICANON: u32 = 2;
const ECHO: u32 = 0o10;
const ECHOE: u32 = 0o20;
const ECHOK: u32 = 0o40;
const ECHONL: u32 = 0o100;
const TOSTOP: u32 = 0o400;
const ECHOCTL: u32 = 0o1000;
const VINTR: usize = 0;
const VQUIT: usize = 1;
const VERASE: usize = 2;
const VKILL: usize = 3;
const VEOF: usize = 4;
const VMIN: usize = 6;
const VSUSP: usize = 10;
const VWERASE: usize = 14;
const INPUT_MAX: usize = 65536;
/// What a terminal may hold each way even in a machine that is full, so that no one waits for ever.
pub(crate) const FREE_TTY: usize = 4096;

impl Tty {
    pub fn new() -> Tty {
        Tty {
            iflag: 0o2400,
            oflag: OPOST | ONLCR,
            cflag: 0o277,
            lflag: 0o105073,
            cc: [3, 28, 127, 21, 4, 0, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22, 0, 0, 0],
            rows: 24,
            cols: 80,
            input: VecDeque::new(),
            lines: VecDeque::new(),
            edit: Vec::new(),
            dir: 0,
            mode: 0o620,
            n: 0,
            output: VecDeque::new(),
            host: 0,
            fg: 0,
            sid: 0,
            masters: 0,
            slaves: 0,
            used: false,
            locked: false,
            gen: 0,
        }
    }
    pub(crate) fn canon(&self) -> bool {
        self.lflag & ICANON != 0
    }
    fn readable(&self) -> bool {
        if self.canon() {
            !self.lines.is_empty()
        } else {
            !self.input.is_empty()
        }
    }
}

impl Machine {
    /// Output processing, then on to the host or the pty master.
    /// The most a terminal may hold each way now.
    fn tty_most(&self) -> usize {
        if self.room_for(INPUT_MAX * 2).is_ok() {
            INPUT_MAX
        } else {
            FREE_TTY
        }
    }
    pub fn tty_emit(&mut self, t: u32, data: &[u8]) {
        let most = self.tty_most();
        let Some(tty) = self.ttys.get_mut(t) else { return };
        let mut v = Vec::with_capacity(data.len() + 8);
        if tty.oflag & OPOST != 0 && tty.oflag & (ONLCR | OCRNL) != 0 {
            for &b in data {
                if b == b'\n' && tty.oflag & ONLCR != 0 {
                    v.push(b'\r');
                }
                v.push(if b == b'\r' && tty.oflag & OCRNL != 0 { b'\n' } else { b });
            }
        } else {
            v.extend_from_slice(data);
        }
        tty.gen += 1;
        if tty.host != 0 {
            let pid = tty.host;
            self.emit(Event::Output { pid, fd: 1, data: v });
        } else {
            let room = (most * 2).saturating_sub(tty.output.len());
            tty.output.extend(&v[..v.len().min(room)]);
            self.wake(Chan::TtyW(t));
        }
    }
    /// Keystrokes from the host or the pty master. Returns the bytes taken.
    pub fn tty_input(&mut self, t: u32, data: &[u8]) -> usize {
        let mut echo: Vec<u8> = Vec::new();
        let mut sigs = Vec::new();
        let most = self.tty_most();
        let Some(tty) = self.ttys.get_mut(t) else { return 0 };
        let mut taken = 0;
        for &b in data {
            // Lines are counted as well: an end of file on an empty line is one without a byte.
            if tty.input.len() + tty.edit.len() >= most || tty.lines.len() >= most {
                break;
            }
            taken += 1;
            let b = match b {
                b'\r' if tty.iflag & IGNCR != 0 => continue,
                b'\r' if tty.iflag & ICRNL != 0 => b'\n',
                b'\n' if tty.iflag & INLCR != 0 => b'\r',
                b => b,
            };
            let is = |i: usize| tty.cc[i] != 0 && tty.cc[i] == b;
            if tty.lflag & ISIG != 0 {
                let s = if is(VINTR) {
                    SIGINT
                } else if is(VQUIT) {
                    SIGQUIT
                } else if is(VSUSP) {
                    SIGTSTP
                } else {
                    0
                };
                if s != 0 {
                    sigs.push(s);
                    tty.edit.clear();
                    tty.input.clear();
                    tty.lines.clear();
                    if tty.lflag & ECHO != 0 {
                        echo.extend([b'^', b ^ 0x40]);
                    }
                    continue;
                }
            }
            let show = |echo: &mut Vec<u8>, b: u8| {
                if tty.lflag & ECHO != 0 {
                    if b < 32 && !matches!(b, b'\n' | b'\t') && tty.lflag & ECHOCTL != 0 {
                        echo.extend([b'^', b ^ 0x40]);
                    } else {
                        echo.push(b);
                    }
                } else if b == b'\n' && tty.lflag & ECHONL != 0 {
                    echo.push(b);
                }
            };
            if !tty.canon() {
                show(&mut echo, b);
                tty.input.push_back(b);
                continue;
            }
            if is(VEOF) {
                let line = std::mem::take(&mut tty.edit);
                tty.lines.push_back(line.len());
                tty.input.extend(line);
            } else if is(VERASE) || is(VWERASE) || is(VKILL) {
                let one = is(VERASE);
                let word = is(VWERASE);
                let mut seen = false;
                while let Some(&c) = tty.edit.last() {
                    if word && seen && c == b' ' {
                        break;
                    }
                    seen |= c != b' ';
                    // Remove a whole UTF-8 sequence.
                    while tty.edit.pop().is_some_and(|c| c & 0xc0 == 0x80) {}
                    if tty.lflag & (ECHO | ECHOE) == ECHO | ECHOE {
                        echo.extend(b"\x08 \x08");
                        if c < 32 && tty.lflag & ECHOCTL != 0 {
                            echo.extend(b"\x08 \x08");
                        }
                    }
                    if one {
                        break;
                    }
                }
                if tty.lflag & (ECHO | ECHOE | ECHOK) == ECHO | ECHOK && !one {
                    echo.push(b'\n');
                }
            } else {
                show(&mut echo, b);
                tty.edit.push(b);
                if b == b'\n' {
                    let line = std::mem::take(&mut tty.edit);
                    tty.lines.push_back(line.len());
                    tty.input.extend(line);
                }
            }
        }
        tty.gen += 1;
        let fg = tty.fg;
        for sig in sigs {
            self.send_pgrp(fg, SigInfo { sig, code: SI_KERNEL, ..Default::default() });
        }
        if !echo.is_empty() {
            self.tty_emit(t, &echo);
        }
        self.wake(Chan::TtyR(t));
        taken
    }
    pub fn drop_tty(&mut self, t: u32, master: bool) {
        let Some(tty) = self.ttys.get_mut(t) else { return };
        if master {
            tty.masters = tty.masters.saturating_sub(1);
        } else {
            tty.slaves = tty.slaves.saturating_sub(1);
        }
        tty.gen += 1;
        let (gone_m, sid, host, none) = (tty.host == 0 && tty.masters == 0, tty.sid, tty.host, tty.masters + tty.slaves == 0);
        if master && gone_m {
            self.pts_node(t, None);
            for sig in [SIGHUP, SIGCONT] {
                if sid != 0 {
                    self.send_sig(sid, None, SigInfo { sig, code: SI_KERNEL, ..Default::default() });
                }
            }
        }
        if none {
            if let Some(dir) = self.ttys.remove(t).map(|t| t.dir).filter(|&d| d != 0) {
                self.fs.decref(dir);
            }
            self.host_ttys.retain(|h| h.0 != host);
            for p in self.procs.keys() {
                if self.procs.get(p).is_some_and(|p| p.tty == Some(t)) {
                    if let Some(p) = self.procs.get_mut(p) {
                        p.tty = None;
                    }
                }
            }
        }
        self.wake(Chan::TtyR(t));
        self.wake(Chan::TtyW(t));
    }
    /// Create or remove /dev/pts/N.
    fn pts_node(&mut self, t: u32, owner: Option<(u32, u32)>) {
        let c = Cred::root();
        let Some((dir, mode)) = self.ttys.get(t).map(|t| (t.dir, t.mode)) else { return };
        let Ok(d) = (if dir != 0 { Ok(dir) } else { self.fs.resolve(ROOT, b"/dev/pts", true, &c) }) else { return };
        let n = self.ttys.get(t).map_or(t, |t| t.n);
        let name = n.to_string();
        let _ = self.fs.unlink(d, name.as_bytes(), &c);
        if let Some((u, g)) = owner {
            if let Ok(i) = self.fs.mknod(d, name.as_bytes(), Kind::Char, mode, 136 << 8 | n as u64, &c) {
                let _ = self.fs.chown(i, Some(u), Some(g), &c);
            }
        }
    }
}

impl K<'_> {
    pub fn open_ptmx(&mut self, flags: u32, ino: Ino, m: u32) -> Result<u32, Errno> {
        if self.m.ttys.len() >= MAX_TTYS {
            return Err(Errno::ENOSPC);
        }
        // The terminals of a devpts of its own appear there, others in that of the machine.
        let own = self.m.mounts.get(m).filter(|m| m.kind == crate::mount::DEVPTS);
        let (dir, mode) = own.map_or((0, 0o620), |m| (m.top, m.mode));
        // The lowest number that no terminal of this devpts has.
        let taken: std::collections::BTreeSet<u32> =
            self.m.ttys.iter().filter(|(_, x)| x.dir == dir && x.host == 0).map(|(_, x)| x.n).collect();
        let n = (0..).find(|n| !taken.contains(n)).unwrap_or(0);
        let t = self.m.ttys.insert(Tty { masters: 1, locked: true, rows: 0, cols: 0, dir, mode, n, ..Tty::new() });
        let f = self.m.new_file(FileKind::Ptm(t), flags, ino).inspect_err(|_| {
            self.m.ttys.remove(t);
        })?;
        if let Some(f) = self.m.files.get_mut(f) {
            f.m = m;
        }
        if dir != 0 {
            self.m.fs.incref(dir);
        }
        let c = self.cred();
        let _ = self.fsw();
        self.m.pts_node(t, Some((c.uid, c.gid)));
        Ok(f)
    }
    /// `m`: the mount of its file, or `NO_MOUNT`.
    pub fn open_tty(&mut self, t: u32, flags: u32, ino: Ino, m: u32) -> Result<u32, Errno> {
        let tty = self.m.ttys.get_mut(t).ok_or(Errno::ENXIO)?;
        if tty.locked || (tty.host == 0 && tty.masters == 0) {
            return Err(Errno::EIO);
        }
        tty.slaves += 1;
        tty.used = true;
        let f = self.m.new_file(FileKind::Tty(t), flags, ino).inspect_err(|_| self.m.drop_tty(t, false))?;
        if let Some(f) = self.m.files.get_mut(f) {
            f.m = m;
        }
        Ok(f)
    }
    /// Opening a free terminal as a session leader without one makes it the controlling terminal.
    pub fn maybe_ctty(&mut self, t: u32) {
        let (pid, sid, pg, has) = {
            let p = self.proc();
            (p.pid, p.sid, p.pgid, p.tty.is_some())
        };
        if pid == sid && !has && self.m.ttys.get(t).is_some_and(|t| t.sid == 0) {
            if let Some(t) = self.m.ttys.get_mut(t) {
                (t.sid, t.fg) = (sid, pg);
            }
            self.proc_mut().tty = Some(t);
        }
    }
    /// Background access to the controlling terminal stops the process group.
    fn tty_job(&mut self, t: u32, sig: i32) -> Result<(), Errno> {
        let p = self.proc();
        let Some(tty) = self.m.ttys.get(t) else { return Err(Errno::EIO) };
        if p.tty != Some(t) || tty.fg == p.pgid || tty.fg == 0 {
            return Ok(());
        }
        let ignored = p.actions.get(sig as usize).is_some_and(|a| a.handler == SIG_IGN) || self.task().mask & bit(sig) != 0;
        if ignored {
            return if sig == SIGTTIN { Err(Errno::EIO) } else { Ok(()) };
        }
        let pg = p.pgid;
        self.m.send_pgrp(pg, SigInfo { sig, code: SI_KERNEL, ..Default::default() });
        self.task_mut().check = true;
        Err(crate::kern::BLOCK)
    }
    pub fn tty_read(&mut self, t: u32, iov: &Iov, nb: bool) -> Res {
        self.tty_job(t, SIGTTIN)?;
        let tty = self.m.ttys.get_mut(t).ok_or(Errno::EIO)?;
        if !tty.readable() {
            if tty.host == 0 && tty.masters == 0 {
                return Err(Errno::EIO);
            }
            if !tty.canon() && tty.cc[VMIN] == 0 {
                return Ok(0);
            }
            return Err(if nb { Errno::EAGAIN } else { self.block_on(Chan::TtyR(t)) });
        }
        let canon = tty.canon();
        let max = if canon { tty.lines.front().copied().unwrap_or(0) } else { usize::MAX };
        let mut q = std::mem::take(&mut tty.input);
        let r = self.drain_to(&mut q, iov, 0, max, 1, false);
        let tty = self.m.ttys.get_mut(t).ok_or(Errno::EIO)?;
        tty.input = q;
        let n = r?;
        if canon {
            if n >= max {
                tty.lines.pop_front();
            } else if let Some(l) = tty.lines.front_mut() {
                *l -= n;
            }
        }
        Ok(n as u64)
    }
    pub fn tty_write(&mut self, t: u32, iov: &Iov, nb: bool) -> Res {
        if self.m.ttys.get(t).is_some_and(|t| t.lflag & TOSTOP != 0) {
            self.tty_job(t, SIGTTOU)?;
        }
        let tty = self.m.ttys.get(t).ok_or(Errno::EIO)?;
        if tty.host == 0 {
            if tty.masters == 0 {
                return Err(Errno::EIO);
            }
            if tty.output.len() >= self.m.tty_most() {
                return match self.done {
                    0 if nb => Err(Errno::EAGAIN),
                    n if nb => Ok(n),
                    _ => Err(self.block_on(Chan::TtyW(t))),
                };
            }
        }
        self.write_pieces(iov, |k, v| {
            k.m.tty_emit(t, v);
            v.len()
        })
    }
    pub fn tty_out(&mut self, t: u32, data: &[u8]) {
        self.m.tty_emit(t, data);
    }
    pub fn ptm_read(&mut self, t: u32, iov: &Iov, nb: bool) -> Res {
        let tty = self.m.ttys.get_mut(t).ok_or(Errno::EIO)?;
        if tty.output.is_empty() {
            if tty.used && tty.slaves == 0 {
                return Err(Errno::EIO);
            }
            return Err(if nb { Errno::EAGAIN } else { self.block_on(Chan::TtyW(t)) });
        }
        let mut q = std::mem::take(&mut tty.output);
        let r = self.drain_to(&mut q, iov, 0, usize::MAX, 1, false);
        if let Some(tty) = self.m.ttys.get_mut(t) {
            tty.output = q;
        }
        self.m.wake(Chan::TtyW(t));
        r.map(|n| n as u64)
    }
    pub fn ptm_write(&mut self, t: u32, iov: &Iov) -> Res {
        self.write_pieces(iov, |k, v| k.m.tty_input(t, v))
    }
    /// One pass of a terminal write; `f` says how much was taken.
    fn write_pieces(&mut self, iov: &Iov, f: impl FnOnce(&mut Self, &[u8]) -> usize) -> Res {
        let done = self.done as usize;
        let mut v = Vec::new();
        let want = iov.len().saturating_sub(done).min(32768);
        let r = self.gather(iov, done, want, |p| p.push_to(&mut v));
        let got = match r.and_then(|n| self.pieces(iov, done, n, want, (2048, 2048))) {
            Ok(n) => n,
            Err(_) if done > 0 => return Ok(done as u64),
            Err(e) => return Err(e),
        };
        v.truncate(got);
        let n = f(self, &v);
        if n == 0 && got > 0 && done == 0 {
            return Err(Errno::EAGAIN);
        }
        self.done = (done + n) as u64;
        if n < got || n == 0 || done + n >= iov.len() {
            Ok(self.done)
        } else {
            Err(MORE)
        }
    }
    pub fn tty_poll(&self, t: u32, master: bool) -> (u32, u64, u64) {
        let Some(tty) = self.m.ttys.get(t) else { return (HUP, 0, 0) };
        let hup = if master { tty.used && tty.slaves == 0 } else { tty.host == 0 && tty.masters == 0 };
        let rd = if master { !tty.output.is_empty() } else { tty.readable() };
        let wr = master || tty.output.len() < self.m.tty_most();
        (if rd { RD } else { 0 } | if wr { WR } else { 0 } | if hup { HUP } else { 0 }, tty.gen, tty.gen)
    }
    /// `readable`: whether the descriptor was opened for reading.
    /// `m`: the mount of the descriptor's file.
    pub fn tty_ioctl(&mut self, t: u32, master: bool, cmd: u32, arg: u64, readable: bool, m: u32) -> Res {
        let tty = self.m.ttys.get(t).ok_or(Errno::EIO)?.clone();
        let (pid, sid, pgid, ctty) = {
            let p = self.proc();
            (p.pid, p.sid, p.pgid, p.tty)
        };
        match cmd {
            // TCGETS, and TCGETS2, the only form glibc uses since 2.42 (isatty, tcgetattr)
            0x5401 | 0x802c_542a => {
                let mut b = Vec::with_capacity(44);
                for v in [tty.iflag, tty.oflag, tty.cflag, tty.lflag] {
                    b.extend(v.to_le_bytes());
                }
                b.push(0);
                b.extend(tty.cc);
                if cmd != 0x5401 {
                    const SPEED: [u32; 16] = [0, 50, 75, 110, 134, 150, 200, 300, 600, 1200, 1800, 2400, 4800, 9600, 19200, 38400];
                    let v = if tty.cflag & 0x1000 == 0 { SPEED[tty.cflag as usize & 15] } else { 38400 };
                    b.extend(v.to_le_bytes());
                    b.extend(v.to_le_bytes());
                }
                self.put(arg, &b)?;
            }
            // TCSETS*, and TCSETS2*, whose extra speeds mean nothing here
            0x5402..=0x5404 | 0x402c_542b..=0x402c_542d => {
                if !master {
                    self.tty_job(t, SIGTTOU)?;
                }
                let b: [u8; 36] = self.get_n(arg)?;
                let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
                let x = self.m.ttys.get_mut(t).ok_or(Errno::EIO)?;
                let was = x.canon();
                (x.iflag, x.oflag, x.cflag, x.lflag) = (w(0), w(1), w(2), w(3));
                x.cc.copy_from_slice(&b[17..36]);
                if matches!(cmd, 0x5404 | 0x402c_542d) {
                    x.input.clear();
                    x.lines.clear();
                    x.edit.clear();
                }
                if was != x.canon() {
                    // Everything typed so far becomes readable; back in canonical mode it is a line.
                    let e = std::mem::take(&mut x.edit);
                    x.input.extend(e);
                    x.lines.clear();
                    if x.canon() && !x.input.is_empty() {
                        x.lines.push_back(x.input.len());
                    }
                    self.m.wake(Chan::TtyR(t));
                }
            }
            0x540b => {
                let x = self.m.ttys.get_mut(t).ok_or(Errno::EIO)?;
                if arg != 1 {
                    x.input.clear();
                    x.lines.clear();
                    x.edit.clear();
                }
            }
            // TCSBRK, TCXONC
            0x5409 | 0x540a | 0x5425 => {}
            // TIOCSCTTY, as Linux's `tiocsctty`.
            0x540e => {
                if pid == sid && tty.sid == sid {
                    return Ok(0);
                }
                if pid != sid || ctty.is_some() {
                    return Err(Errno::EPERM);
                }
                // In the machine's first user namespace, as Linux's `capable`.
                let admin = self.capable_in(0, cap::SYS_ADMIN);
                if tty.sid != 0 {
                    // Another session's: only taken away with arg 1 and the right, and then that session has it no more.
                    if arg != 1 || !admin {
                        return Err(Errno::EPERM);
                    }
                    for p in self.m.procs.keys() {
                        if let Some(p) = self.m.procs.get_mut(p).filter(|p| p.sid == tty.sid && p.tty == Some(t)) {
                            p.tty = None;
                        }
                    }
                }
                if !readable && !admin {
                    return Err(Errno::EPERM);
                }
                let x = self.m.ttys.get_mut(t).ok_or(Errno::EIO)?;
                (x.sid, x.fg) = (sid, pgid);
                self.proc_mut().tty = Some(t);
            }
            0x5422 => {
                if ctty != Some(t) {
                    return Err(Errno::ENOTTY);
                }
                self.proc_mut().tty = None;
                if pid == sid {
                    if let Some(x) = self.m.ttys.get_mut(t) {
                        (x.sid, x.fg) = (0, 0);
                    }
                }
            }
            0x540f => {
                if !master && ctty != Some(t) {
                    return Err(Errno::ENOTTY);
                }
                self.put_u32(arg, if tty.fg == 0 { i32::MAX as u32 } else { self.vp(tty.fg) })?;
            }
            0x5410 => {
                if ctty != Some(t) || tty.sid != sid {
                    return Err(Errno::ENOTTY);
                }
                self.tty_job(t, SIGTTOU)?;
                let g = self.get_u32(arg)?;
                let g = self.rp(g)?;
                if !self.m.procs.iter().any(|(_, p)| p.pgid == g && p.sid == sid) {
                    return Err(Errno::EPERM);
                }
                self.m.ttys.get_mut(t).ok_or(Errno::EIO)?.fg = g;
            }
            0x5429 => {
                if tty.sid == 0 || (!master && ctty != Some(t)) {
                    return Err(Errno::ENOTTY);
                }
                self.put_u32(arg, self.vp(tty.sid))?;
            }
            0x5413 => self.put_u64(arg, tty.rows as u64 | (tty.cols as u64) << 16)?,
            0x5414 => {
                let v = self.get_u64(arg)?;
                self.m.tty_resize(t, v as u16, (v >> 16) as u16);
            }
            0x8004_5430 if master => self.put_u32(arg, tty.n)?,
            0x4004_5431 if master => {
                let v = self.get_u32(arg)?;
                self.m.ttys.get_mut(t).ok_or(Errno::EIO)?.locked = v != 0;
            }
            // TIOCGPTPEER
            0x5441 if master => {
                // The same node as by name, in the devpts that shows it, or `ttyname` (OpenSSH) finds no terminal; on the mount that the
                // master was opened through, as Linux takes.
                let c = Cred::root();
                let dir = if tty.dir != 0 { Ok(tty.dir) } else { self.m.fs.resolve(ROOT, b"/dev/pts", true, &c) };
                let ino = dir.and_then(|d| self.m.fs.lookup(d, tty.n.to_string().as_bytes(), &c)).unwrap_or(0);
                let f = self.open_tty(t, arg as u32 & 0o4003, ino, if ino != 0 { m } else { NO_MOUNT })?;
                return self.install(f, 0, arg & 0o2000000 != 0);
            }
            _ => return Err(Errno::ENOTTY),
        }
        Ok(0)
    }
}
impl Machine {
    /// The device of terminal `t`: 136 and its number in its devpts, or the console's, 5:1, for a terminal of the host, which
    /// `/proc/PID/fd` calls `/dev/console`. So no terminal of the host has the number of one in /dev/pts.
    pub fn tty_dev(&self, t: u32) -> u64 {
        match self.ttys.get(t) {
            Some(x) if x.host == 0 => 136 << 8 | x.n as u64,
            _ => crate::vfs::DEV_CONSOLE,
        }
    }
    pub fn tty_resize(&mut self, t: u32, rows: u16, cols: u16) {
        let Some(x) = self.ttys.get_mut(t) else { return };
        if (x.rows, x.cols) != (rows, cols) {
            (x.rows, x.cols) = (rows, cols);
            let fg = x.fg;
            if fg != 0 {
                self.send_pgrp(fg, SigInfo { sig: SIGWINCH, code: SI_KERNEL, ..Default::default() });
            }
        }
    }
}
