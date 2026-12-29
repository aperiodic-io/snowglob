//! Connections of clients, who send what they like. Whoever reads from one shows that its thread has the filter for that: a
//! [`Strict`] exists only on a thread that has asked for it (sandbox.rs), and there is no other way to the bytes.
//!
//! ```
//! # use snowglob_dome::{foreign::Foreign, sandbox::guest_thread};
//! fn answers(s: Foreign<std::net::TcpStream>) {
//!     std::thread::spawn(move || s.open(guest_thread()));
//! }
//! ```
//! A thread that has not asked for the filter can't show that it did, not even with the word of another:
//! ```compile_fail,E0277
//! # use snowglob_dome::{foreign::Foreign, sandbox::guest_thread};
//! fn answers(s: Foreign<std::net::TcpStream>) {
//!     let strict = guest_thread();
//!     std::thread::spawn(move || s.open(strict));
//! }
//! ```
//! ```compile_fail,E0616
//! # use snowglob_dome::foreign::Foreign;
//! fn answers(s: Foreign<std::net::TcpStream>) -> std::net::TcpStream {
//!     s.0
//! }
//! ```
use std::net::{IpAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};

pub use crate::sandbox::Strict;

pub struct Foreign<S>(S);
impl<S: AsRawFd> Foreign<S> {
    pub fn new(s: S) -> Foreign<S> {
        Foreign(s)
    }
    pub fn open(self, _: Strict) -> S {
        self.0
    }
    /// What is there of the next bytes, which stay. It does not wait.
    pub fn peek(&self, buf: &mut [u8], _: Strict) -> std::io::Result<usize> {
        let (to, len) = (buf.as_mut_ptr().cast(), buf.len());
        let how = libc::MSG_PEEK | libc::MSG_DONTWAIT;
        // SAFETY: the buffer is ours.
        let n = unsafe { libc::recv(self.0.as_raw_fd(), to, len, how) };
        if n < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }
    /// A short answer. It does not wait, and nobody needs to know if it fails.
    pub fn say(&self, b: &[u8]) {
        // SAFETY: the bytes are there.
        unsafe { libc::send(self.0.as_raw_fd(), b.as_ptr().cast(), b.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
    }
    /// Only news wake `ep`, so an unfinished request costs nothing until more of it comes. What is there now is news.
    pub fn watch(&self, ep: &OwnedFd, id: u64) -> bool {
        let mut e = libc::epoll_event { events: (libc::EPOLLIN | libc::EPOLLRDHUP | libc::EPOLLET) as u32, u64: id };
        // SAFETY: both descriptors are open.
        unsafe { libc::epoll_ctl(ep.as_raw_fd(), libc::EPOLL_CTL_ADD, self.0.as_raw_fd(), &mut e) == 0 }
    }
    pub fn forget(&self, ep: &OwnedFd) {
        // SAFETY: as above; the event is not used.
        unsafe { libc::epoll_ctl(ep.as_raw_fd(), libc::EPOLL_CTL_DEL, self.0.as_raw_fd(), std::ptr::null_mut()) };
    }
}
impl Foreign<TcpStream> {
    pub fn accept(l: &TcpListener) -> std::io::Result<Self> {
        l.accept().map(|s| Foreign(s.0))
    }
    /// Reading and writing give up after `t`.
    pub fn prepare(&self, t: std::time::Duration) {
        let _ = self.0.set_nodelay(true);
        let _ = self.0.set_read_timeout(Some(t));
        let _ = self.0.set_write_timeout(Some(t));
    }
    /// One client, as far as an address tells: with IPv6 everybody has a whole /64.
    pub fn source(&self) -> u64 {
        self.0.peer_addr().map_or(0, |a| number(a.ip()))
    }
}
/// See `Foreign::source`.
pub fn number(a: IpAddr) -> u64 {
    match a.to_canonical() {
        IpAddr::V4(a) => a.to_bits().into(),
        IpAddr::V6(a) => u64::from_be_bytes(a.octets()[..8].try_into().unwrap()),
    }
}
impl Foreign<UnixStream> {
    pub fn accept_unix(l: &UnixListener) -> std::io::Result<Self> {
        l.accept().map(|s| Foreign(s.0))
    }
}
