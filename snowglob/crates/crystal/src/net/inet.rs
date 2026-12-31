//! AF_INET and AF_INET6: ports, which addresses are ours, and TCP connections with the host.
use super::*;

impl Machine {
    pub(super) fn unlisten(&mut self, family: u16, net: u32, a: &Addr) {
        if let (true, Addr::Inet(a)) = (family != UNIX && net == 0, a) {
            if !self.ports().contains(&a.port()) {
                self.emit(Event::Unlisten { port: a.port() });
            }
        }
    }
    /// What the host can connect to: only in the first namespace.
    pub fn ports(&self) -> Vec<u16> {
        let mut v: Vec<u16> = self
            .socks
            .iter()
            .filter(|(_, s)| s.listening && s.family != UNIX && s.net == 0 && s.dev() != LO)
            .map(|(_, s)| s.port())
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    pub(super) fn free_port(&mut self, net: u32, ty: u8) -> Result<u16, Errno> {
        for _ in 0..28232 {
            let p = self.next_port;
            self.next_port = if p >= 60999 { 32768 } else { p + 1 };
            if !self.socks.iter().any(|(_, s)| s.ty == ty && s.net == net && s.port() == p) {
                return Ok(p);
            }
        }
        Err(Errno::EADDRINUSE)
    }
    // ---- host side ----
    fn host_listener(&self, port: u16, peer: SocketAddr) -> Option<u32> {
        self.lookup(0, ETH, STREAM, peer, (GUEST_IP, port).into())
            .or_else(|| self.lookup(0, ETH, STREAM, peer, (Ipv4Addr::LOCALHOST, port).into()))
            .or_else(|| self.lookup(0, ETH, STREAM, peer, (Ipv6Addr::LOCALHOST, port).into()))
    }
    /// Whether a port has listeners and all their queues are full.
    pub fn host_full(&self, port: u16) -> bool {
        let mine = |s: &Sock| s.listening && s.family != UNIX && matches!(s.local, Addr::Inet(a) if a.port() == port);
        let mut l = self.socks.iter().filter(|(_, s)| mine(s)).map(|(_, s)| s.accept.len() > s.backlog).peekable();
        l.peek().is_some() && l.all(|full| full)
    }
    /// Would `host_connect` find a listener whose queue is full?
    pub fn host_waits(&self, port: u16, peer: SocketAddr) -> bool {
        self.host_listener(port, peer).is_some_and(|l| !self.accept_room(l))
    }
    pub fn host_connect(&mut self, port: u16, peer: SocketAddr) -> Result<ConnId, Errno> {
        if self.socks.len() >= MAX_FILES || self.no_more_queues() {
            return Err(Errno::ENFILE);
        }
        let l = self.host_listener(port, peer).ok_or(Errno::ECONNREFUSED)?;
        if !self.accept_room(l) {
            return Err(Errno::EAGAIN);
        }
        let ls = self.socks.get(l).ok_or(Errno::ECONNREFUSED)?;
        let family = ls.family;
        let map = |a: SocketAddr| match (family, a.ip()) {
            (INET6, IpAddr::V4(v)) => (v.to_ipv6_mapped(), a.port()).into(),
            _ => a,
        };
        let ip = if let Addr::Inet(a) = ls.local { a.ip() } else { GUEST_IP.into() };
        let ip = if any(ip) {
            if peer.ip().is_loopback() {
                Ipv4Addr::LOCALHOST.into()
            } else {
                GUEST_IP.into()
            }
        } else {
            ip
        };
        let c = self.next_conn;
        self.next_conn += 1;
        let mut s = Sock::new(family, STREAM, ls.cred, 0);
        s.local = Addr::Inet(map((ip, port).into()));
        s.remote = Addr::Inet(map(peer));
        s.peer = Peer::Host(c);
        s.bound = self.syscalls;
        s.serial = 1 << 63 | c;
        let id = self.socks.insert(s);
        self.conns.push((c, id));
        self.enqueue(l, id);
        Ok(c)
    }
    fn conn_sock(&self, c: ConnId) -> Option<u32> {
        self.conns.iter().find(|x| x.0 == c).map(|x| x.1)
    }
    pub fn host_send(&mut self, c: ConnId, data: &[u8]) -> usize {
        let Some(id) = self.conn_sock(c) else { return 0 };
        self.weigh();
        let held = self.socks.get(id).map_or(0, |s| s.rx.len());
        // The host tries again when the guest has read: an empty one always takes something.
        let cap = self.buf_cap().min(held + self.queue_room(65536, held));
        let Some(s) = self.socks.get_mut(id) else { return 0 };
        if s.eof {
            return 0;
        }
        let n = data.len().min(cap.saturating_sub(s.rx.len()));
        if n > 0 {
            s.rx.extend(&data[..n]);
            s.rgen += 1;
            self.wake(Chan::SockR(id));
        }
        n
    }
    pub fn host_shutdown(&mut self, c: ConnId, close: bool) {
        let Some(id) = self.conn_sock(c) else { return };
        if let Some(s) = self.socks.get_mut(id) {
            s.eof = true;
            s.rgen += 1;
            if close {
                s.peer = Peer::Gone;
                s.wgen += 1;
            }
        }
        if close {
            self.conns.retain(|x| x.0 != c);
            self.wake(Chan::SockW(id));
        }
        self.wake(Chan::SockR(id));
    }
    pub fn host_dialed(&mut self, c: ConnId, errno: i32) {
        let Some(id) = self.conn_sock(c) else { return };
        let Some(s) = self.socks.get_mut(id).filter(|s| s.peer == Peer::Dialing(c)) else { return };
        s.rgen += 1;
        s.wgen += 1;
        if errno == 0 {
            s.peer = Peer::Host(c);
        } else {
            // Others would mean something else to the system call that returns it.
            let errno = if (1..=ERRNO_MAX).contains(&errno) { errno } else { Errno::ECONNREFUSED.0 };
            (s.peer, s.remote, s.err) = (Peer::None, Addr::None, errno);
            // As for one that nobody on this machine waits for.
            (s.rd_shut, s.wr_shut) = (true, true);
            self.conns.retain(|x| x.0 != c);
        }
        self.wake(Chan::SockR(id));
        self.wake(Chan::SockW(id));
    }
    pub fn host_reset(&mut self, c: ConnId) {
        let Some(id) = self.conn_sock(c) else { return };
        let Some(s) = self.socks.get_mut(id) else { return };
        if s.peer == Peer::Dialing(c) {
            return self.host_dialed(c, Errno::ECONNRESET.0);
        }
        self.conns.retain(|x| x.0 != c);
        self.reset(id);
    }
}

impl K<'_> {
    /// An address of this machine in this namespace: the first has loopback and its own, any other what its lo has.
    pub fn here(&self, net: u32, ip: IpAddr) -> bool {
        match v4(ip) {
            Some(a) if net != 0 => a.is_unspecified() || self.m.nets.get(net).is_some_and(|n| n.holds(a)),
            _ => local(ip),
        }
    }
    /// The address that a packet to `to` leaves network `net` from, if the socket has none of its own.
    pub(super) fn source_from(&self, net: u32, to: IpAddr) -> IpAddr {
        let own = v4(to).filter(|_| net != 0).and_then(|a| self.m.nets.get(net)?.source_on_lo(a));
        match own {
            Some(a) if to.is_ipv6() => a.to_ipv6_mapped().into(),
            Some(a) => a.into(),
            None => source(to),
        }
    }
    pub fn net_up(&self, net: u32) -> bool {
        self.m.nets.get(net).is_some_and(|n| n.up)
    }
    /// Namespaces other than the first reach themselves, once their loopback device is up, and nothing else.
    pub(super) fn reach(&self, net: u32, ip: IpAddr) -> Result<(), Errno> {
        if net == 0 || (self.here(net, ip) && self.net_up(net)) {
            Ok(())
        } else {
            Err(Errno::ENETUNREACH)
        }
    }
    /// The device a socket is bound to leads there: loopback to this machine only, the other one to all else.
    pub(super) fn by_dev(&self, id: u32, ip: IpAddr) -> Result<(), Errno> {
        let net = self.s(id)?.net;
        let local = local(ip) || self.here(net, ip);
        match self.s(id)?.dev() {
            0 => Ok(()),
            d if (d == LO) == local => Ok(()),
            _ => Err(Errno::ENETUNREACH),
        }
    }
    /// A port for a socket that has none, for every address.
    pub(super) fn auto_bind(&mut self, id: u32) -> Result<(), Errno> {
        let s = self.s(id)?;
        let ip: IpAddr = if s.family == INET { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
        let p = self.m.free_port(s.net, s.ty)?;
        let now = self.m.syscalls;
        let s = self.s_mut(id)?;
        match &mut s.local {
            Addr::Inet(a) => a.set_port(p),
            l => *l = Addr::Inet((ip, p).into()),
        }
        s.bound = now;
        Ok(())
    }
    /// The address and port that something to `to` leaves from. Takes a port if the socket has none, but keeps nothing.
    pub(super) fn my_end(&mut self, id: u32, to: IpAddr) -> Result<SocketAddr, Errno> {
        let s = self.s(id)?;
        let to = if s.family == INET6 { v4(to).map_or(to, |i| i.to_ipv6_mapped().into()) } else { plain(to) };
        let from = self.source_from(s.net, to);
        Ok(match s.local {
            // A group is where it listens, not where it sends from.
            Addr::Inet(a) if group(a.ip()).is_some() => (from, a.port()).into(),
            Addr::Inet(a) if !any(a.ip()) && s.bound != 0 => a,
            Addr::Inet(a) if !any(a.ip()) => (a.ip(), self.m.free_port(s.net, s.ty)?).into(),
            Addr::Inet(a) if s.bound != 0 => (from, a.port()).into(),
            _ => (from, self.m.free_port(s.net, s.ty)?).into(),
        })
    }
    /// TCP has a way to where it connects: a new attempt, which forgets how an earlier one ended. Without a way nothing has happened.
    pub(super) fn called(&mut self, id: u32) -> Result<(), Errno> {
        let s = self.s_mut(id)?;
        s.eof = false;
        if s.opt(PRIVATE, CALLED).is_none() {
            s.opts.push((PRIVATE, CALLED, 1));
        }
        Ok(())
    }
    /// A non-blocking TCP connect is already decided, but like Linux says so only when asked again.
    pub(super) fn connecting(&mut self, id: u32) -> Res {
        let s = self.s_mut(id)?;
        s.opts.push((PRIVATE, CONNECTING, 1));
        s.wgen += 1;
        self.m.wake(Chan::SockW(id));
        Err(Errno::EINPROGRESS)
    }
    /// Give a socket that talks to the outside a source address.
    pub(super) fn bind_out(&mut self, id: u32) -> Result<(), Errno> {
        let s = self.s(id)?;
        // A network of a machine's own has no way out.
        if !self.m.outbound || s.net != 0 {
            return Err(Errno::ENETUNREACH);
        }
        let port = match &s.local {
            Addr::Inet(a) if s.bound != 0 && (any(a.ip()) || v4(a.ip()) == Some(GUEST_IP)) => a.port(),
            l if *l == Addr::None || s.bound == 0 => {
                let ty = s.ty;
                self.m.free_port(0, ty)?
            }
            _ => return Err(Errno::EINVAL), // bound to loopback
        };
        let now = self.m.syscalls;
        let s = self.s_mut(id)?;
        s.bound = now;
        s.local = Addr::Inet(as_family(s.family, GUEST_IP, port));
        Ok(())
    }
    /// Ask the host for a connection.
    pub(super) fn dial(&mut self, id: u32, remote: Addr, to: SocketAddr) -> Result<(), Errno> {
        self.bind_out(id)?;
        self.cpu.icount += self.m.conns.len() as u64 / 2; // `close` will look for it
        let conn = self.m.next_conn;
        self.m.next_conn += 1;
        let s = self.s_mut(id)?;
        (s.peer, s.remote) = (Peer::Dialing(conn), remote);
        s.opts.push((PRIVATE, CONNECTING, 1));
        self.m.conns.push((conn, id));
        self.m.emit(Event::Dial { conn, addr: to });
        Ok(())
    }
    pub(super) fn await_dial(&mut self, id: u32) -> Res {
        let t = self.s(id)?.sndtimeo;
        if self.sock_deadline(t)? {
            return Err(Errno::EINPROGRESS);
        }
        Err(self.block_on(Chan::SockW(id)))
    }
}
