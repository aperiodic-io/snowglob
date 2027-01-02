//! What lies in a pipe. As on Linux, a pipe has room for so many pages and not for so many bytes: a write begins a new page unless
//! its end fits behind what was written last, each piece that `splice`, `sendfile` or `tee` bring takes a page of its own, and a
//! page is free again only when it was read to its end. The bytes lie together here; `slots` says how they are spread.
use std::collections::VecDeque;

use snowglob_fs::Ino;

use crate::codec;
use crate::util::FAR;

pub const PAGE: usize = 4096;

/// One page of a pipe (Linux's `pipe_buffer`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slot {
    /// Bytes still to be read, never 0.
    len: u16,
    /// Where they end in the page.
    end: u16,
    /// The next write may go on behind them.
    merge: bool,
    /// Written with O_DIRECT: a read takes no more than this, and what it has no room for is lost.
    packet: bool,
}
codec!(struct Slot { len, end, merge, packet } if slot_ok);
fn slot_ok(s: &Slot) -> bool {
    s.len > 0 && s.len <= s.end && s.end as usize <= PAGE && !(s.merge && s.packet)
}

#[derive(Clone, Default)]
pub struct Pipe {
    buf: VecDeque<u8>,
    /// How `buf` is spread over pages, oldest first.
    slots: VecDeque<Slot>,
    /// Pages there is room for.
    cap: usize,
    pub readers: u32,
    pub writers: u32,
    /// Bumped when the pipe becomes more readable / writable (edge-triggered epoll).
    pub rgen: u64,
    pub wgen: u64,
    /// Inode of a named FIFO, or 0.
    pub fifo: Ino,
    /// Opens so far by readers and writers, for FIFO rendezvous.
    pub ropens: u64,
    pub wopens: u64,
}
codec!(struct Pipe { buf, slots, cap, readers, writers, rgen, wgen, fifo, ropens, wopens } if pipe_ok);
fn pipe_ok(p: &Pipe) -> bool {
    // F_SETPIPE_SZ gives at most 1 MiB.
    (1..=256).contains(&p.cap)
        && p.slots.len() <= p.cap
        && p.slots.iter().map(|s| s.len as usize).sum::<usize>() == p.buf.len()
        && p.readers.max(p.writers) < 1 << 31
        && p.rgen.max(p.wgen).max(p.ropens).max(p.wopens) < FAR
}

impl Pipe {
    /// Of the FIFO `fifo`, with nobody at either end yet.
    pub fn named(pages: usize, fifo: Ino) -> Pipe {
        Pipe { cap: pages, fifo, ..Pipe::default() }
    }
    /// With one reader and one writer, as `pipe` makes it.
    pub fn open(pages: usize) -> Pipe {
        Pipe { readers: 1, writers: 1, ropens: 1, wopens: 1, cap: pages, ..Pipe::default() }
    }
    /// Bytes to read.
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
    /// Pages in use.
    pub fn used(&self) -> usize {
        self.slots.len()
    }
    pub fn pages(&self) -> usize {
        self.cap
    }
    /// What F_GETPIPE_SZ says.
    pub fn size(&self) -> usize {
        self.cap.saturating_mul(PAGE)
    }
    /// Room for so many pages from now on; false if more are in use.
    pub fn resize(&mut self, pages: usize) -> bool {
        let fits = pages >= self.used();
        if fits {
            self.cap = pages;
        }
        fits
    }
    /// What the host spends on the content.
    pub fn held(&self) -> usize {
        self.buf.capacity() + self.slots.capacity() * size_of::<Slot>()
    }
    /// Give back the memory of a pipe that was read empty.
    pub fn trim(&mut self) {
        if self.buf.is_empty() {
            (self.buf, self.slots) = Default::default();
        }
    }

    /// What a write of `len` bytes puts in when `free` pages may be used: how many of its bytes go behind the last ones, and how
    /// many go in altogether. As Linux's `pipe_write`, which tries the last page once, when the call begins (`fresh`), with the
    /// part of the length that fills no page. So up to PAGE bytes go in whole or not at all.
    pub fn plan(&self, free: usize, len: usize, fresh: bool) -> (usize, usize) {
        let part = len % PAGE;
        let fits = |s: &Slot| s.merge && s.end as usize + part <= PAGE;
        let behind = if fresh && self.slots.back().is_some_and(fits) { part } else { 0 };
        (behind, len.min(behind.saturating_add(free.saturating_mul(PAGE))))
    }
    /// The bytes, for who copies to or from the guest with the pipe out of reach; `written` or `read` must follow.
    pub fn take(&mut self) -> VecDeque<u8> {
        std::mem::take(&mut self.buf)
    }
    /// `buf` is the content again, with new bytes at its end: the first `behind` of them go where `plan` said, the others into new pages.
    pub fn written(&mut self, buf: VecDeque<u8>, behind: usize, packet: bool) {
        self.buf = buf;
        let mut new = self.buf.len().saturating_sub(self.slots.iter().map(|s| s.len as usize).sum());
        if let Some(s) = self.slots.back_mut().filter(|_| behind > 0 && new >= behind) {
            s.len += behind as u16;
            s.end += behind as u16;
            new -= behind;
        }
        while new > 0 {
            let n = new.min(PAGE);
            self.slots.push_back(Slot { len: n as u16, end: n as u16, merge: !packet, packet });
            new -= n;
        }
    }
    /// Bytes of a file from its position `at` on: each page of the file takes one of the pipe, and nobody writes behind them.
    pub fn paged(&mut self, at: u64, data: &[u8]) {
        let (mut from, mut left) = ((at % PAGE as u64) as usize, data.len());
        while left > 0 {
            let n = left.min(PAGE - from);
            self.slots.push_back(Slot { len: n as u16, end: (from + n) as u16, merge: false, packet: false });
            (from, left) = (0, left - n);
        }
        self.buf.extend(data);
    }
    /// How many bytes of a file from `at` on `paged` gets into `free` pages.
    pub fn paged_room(free: usize, at: u64) -> usize {
        (free * PAGE).saturating_sub((at % PAGE as u64) as usize)
    }

    /// The bytes that a read of `max` gets: a packet ends it.
    pub fn ahead(&self, max: usize) -> usize {
        let mut n = 0;
        for s in &self.slots {
            n += (s.len as usize).min(max - n);
            if s.packet || n == max {
                break;
            }
        }
        n
    }
    /// `buf` is the content again, and a read of `max` bytes has copied the first `got` to the guest. What was copied of a page in
    /// part, for want of memory there, stays. Gives the bytes read, and whether a page became free.
    pub fn read(&mut self, buf: VecDeque<u8>, got: usize, max: usize) -> (usize, bool) {
        self.buf = buf;
        let (mut n, mut gone, used) = (0, 0, self.used());
        while let Some(s) = self.slots.front_mut() {
            let k = (s.len as usize).min(max - n);
            if k == 0 || n + k > got {
                break;
            }
            n += k;
            let packet = s.packet;
            if packet || k == s.len as usize {
                gone += s.len as usize;
                self.slots.pop_front();
            } else {
                gone += k;
                s.len -= k as u16;
            }
            if packet {
                break;
            }
        }
        self.buf.drain(..gone.min(self.buf.len()));
        (n, self.used() < used)
    }
    /// The first bytes, at most `len`, without taking them.
    pub fn first(&self, len: usize) -> Vec<u8> {
        self.buf.iter().take(len).copied().collect()
    }
    /// `splice` took `n` bytes; of a packet the rest stays one. Whether a page became free.
    pub fn taken(&mut self, n: usize) -> bool {
        let (mut left, used) = (n, self.used());
        while let Some(s) = self.slots.front_mut().filter(|_| left > 0) {
            if left < s.len as usize {
                s.len -= left as u16;
                break;
            }
            left -= s.len as usize;
            self.slots.pop_front();
        }
        self.buf.drain(..n.min(self.buf.len()));
        self.used() < used
    }
    /// What `splice` (`moved`) or `tee` bring from here into `free` pages of another pipe: at most `len` bytes, each page as one,
    /// however few bytes are in it. Only a page that moves whole is still written to.
    pub fn pieces(&self, free: usize, len: usize, moved: bool) -> Passing {
        let (mut slots, mut n) = (vec![], 0);
        for s in self.slots.iter().take(free) {
            let k = (s.len as usize).min(len - n);
            if k == 0 {
                break;
            }
            slots.push(Slot {
                len: k as u16,
                end: s.end - s.len + k as u16,
                merge: s.merge && moved && k == s.len as usize,
                packet: s.packet,
            });
            n += k;
        }
        Passing { slots, data: self.first(n) }
    }
    pub fn add(&mut self, p: Passing) {
        self.slots.extend(p.slots);
        self.buf.extend(p.data);
    }
}
/// Pages on their way from one pipe to another.
pub struct Passing {
    slots: Vec<Slot>,
    data: Vec<u8>,
}
impl Passing {
    pub fn len(&self) -> usize {
        self.data.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::{Codec, R, W};

    struct NoPages;
    impl snowglob_fs::PageSink for NoPages {
        fn page(&mut self, _: &snowglob_flake::Frame) -> u64 {
            0
        }
    }
    impl snowglob_fs::PageSource for NoPages {
        fn page(&mut self, _: u64) -> Option<snowglob_flake::Frame> {
            None
        }
    }
    fn again(p: &Pipe) -> Option<Pipe> {
        let mut out = vec![];
        p.enc(&mut W { out: &mut out, sink: &mut NoPages });
        Pipe::dec(&mut R { inp: &out, src: &mut NoPages })
    }
    /// A snapshot whose pages don't fit its bytes, or that holds more pages than there is room for, would be read wrong later.
    #[test]
    fn a_stored_pipe_that_we_cannot_have_made_is_refused() {
        let good = || {
            let mut p = Pipe::open(2);
            p.paged(4000, &[7; 200]);
            p
        };
        let kept = again(&good()).expect("what we made");
        assert_eq!((kept.first(300), kept.slots), (vec![7; 200], good().slots));
        let bad: [(&str, fn(&mut Pipe)); 9] = [
            ("fewer bytes", |p| _ = p.buf.pop_back()),
            ("more bytes", |p| p.buf.push_back(0)),
            ("more pages than room", |p| p.cap = 1),
            ("no room at all", |p| (p.cap, p.buf, p.slots) = (0, [].into(), [].into())),
            ("more room than anybody gets", |p| p.cap = 257),
            ("an empty page", |p| (p.slots[0].len, p.slots[1].len) = (0, 200)),
            ("past the end of a page", |p| p.slots[0].end = 4097),
            ("before the start of a page", |p| p.slots[0].end = 95),
            ("a packet that is written to", |p| (p.slots[1].merge, p.slots[1].packet) = (true, true)),
        ];
        for (what, f) in bad {
            let mut p = good();
            f(&mut p);
            assert!(again(&p).is_none(), "{what}");
        }
    }
}
