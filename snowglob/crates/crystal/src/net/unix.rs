//! AF_UNIX: names, partners, and who is said to have sent something.
use super::*;

impl Machine {
    /// Whoever sends to this datagram socket by a connection learns that it is gone.
    pub(super) fn forget_partner(&mut self, id: u32) {
        let all: Vec<u32> = self.socks.iter().filter(|(_, s)| s.ty == DGRAM && s.peer == Peer::Sock(id)).map(|s| s.0).collect();
        all.into_iter().for_each(|i| self.lose_partner(i));
    }
    /// News for who sends to the partner that is gone; there is none to read.
    pub(super) fn lose_partner(&mut self, id: u32) {
        if let Some(s) = self.socks.get_mut(id) {
            (s.peer, s.wgen) = (Peer::Gone, s.wgen + 1);
        }
        self.wake(Chan::SockR(id));
        self.wake(Chan::SockW(id));
    }
}

impl K<'_> {
    /// The sender's ids, if one of the two sockets of a stream wants them told, or the receiving one is not accepted yet.
    pub(super) fn sender(&self, id: u32, to: u32) -> Result<Option<(u32, u32, u32)>, Errno> {
        let t = self.s(to)?;
        let asked = self.s(id)?.family == UNIX && (self.s(id)?.flag(1, 16) || t.flag(1, 16) || t.opt(PRIVATE, UNACCEPTED).is_some());
        Ok(asked.then(|| self.my_cred()))
    }
    /// Who is at the other end, as this process sees it.
    pub fn cred_seen(&self, (p, u, g): (u32, u32, u32)) -> [u32; 3] {
        if u == u32::MAX || (p, u, g) == NOBODY {
            [p, u, g]
        } else {
            [self.vp(p), self.vuid(u), self.vgid(g)]
        }
    }
    pub(super) fn my_cred(&self) -> (u32, u32, u32) {
        let p = self.proc();
        (p.pid, self.creds().cred().uid, self.creds().cred().gid)
    }
    /// An AF_UNIX socket got its name after it had a partner or sent something: from now on it is known by it.
    pub(super) fn renamed(&mut self, id: u32) {
        let Some((name, serial)) = self.m.socks.get(id).map(|s| (s.local.clone(), s.serial)) else { return };
        let mut seen = 0;
        let known = |s: &Sock| s.peer == Peer::Sock(id) || s.rq.iter().any(|m| m.owner == (id, serial));
        let who: Vec<u32> = self
            .m
            .socks
            .iter()
            .inspect(|(_, s)| seen += 1 + s.rq.len() as u64)
            .filter(|(_, s)| s.family == UNIX && known(s))
            .map(|s| s.0)
            .collect();
        for i in who {
            let Some(s) = self.m.socks.get_mut(i) else { continue };
            if s.peer == Peer::Sock(id) {
                s.remote = name.clone();
            }
            s.rq.iter_mut().filter(|m| m.owner == (id, serial)).for_each(|m| m.from = name.clone());
        }
        self.cpu.icount += seen * 4;
    }
    /// A name of the kernel's own making.
    pub(super) fn name_unix(&mut self, id: u32) -> Result<(), Errno> {
        let mut b = [0u8; 4];
        self.m.rng.fill(&mut b);
        let name = format!("\0{:05x}", u32::from_le_bytes(b) & 0xfffff);
        let now = self.m.syscalls;
        let s = self.s_mut(id)?;
        (s.local, s.bound) = (Addr::Unix(name.as_bytes().into()), now);
        self.renamed(id);
        Ok(())
    }
    /// The bound AF_UNIX socket of this type behind a name. Names without a file belong to the network of the socket that asks, whoever has it.
    pub(super) fn find_unix(&mut self, net: u32, p: &Arc<[u8]>, ty: u8) -> Result<u32, Errno> {
        // Accepted sockets share the listener's name, but they were never bound.
        if p.first() == Some(&0) {
            return self
                .m
                .socks
                .iter()
                .find(|(_, s)| s.net == net && s.bound != 0 && s.ty == ty && matches!(&s.local, Addr::Unix(q) if q == p))
                .map(|s| s.0)
                .ok_or(Errno::ECONNREFUSED);
        }
        let base = self.fsc().cwd;
        let At::Fs(i) = self.walk(base, p, true)?.at else { return Err(Errno::ECONNREFUSED) };
        let c = self.cred();
        self.m.fs.access(i, 2, &c)?;
        let (id, s) = self.m.socks.iter().find(|(_, s)| s.bound_ino == i).ok_or(Errno::ECONNREFUSED)?;
        if s.ty == ty {
            Ok(id)
        } else {
            Err(Errno::EPROTOTYPE)
        }
    }
    pub(super) fn sought(&mut self, id: u32) {
        if let Some(s) = self.m.socks.get_mut(id).filter(|s| s.opt(PRIVATE, SOUGHT).is_none()) {
            s.opts.push((PRIVATE, SOUGHT, 1));
        }
    }
    /// An AF_UNIX datagram socket has turned from its partner `old` to another, or to nobody.
    pub(super) fn left_partner(&mut self, id: u32, old: Peer, new: Option<u32>) {
        if old != Peer::None {
            self.sought(id); // the old one may still have us for a partner
        }
        let Some(s) = self.m.socks.get_mut(id).filter(|_| old != Peer::None) else { return };
        s.wgen += 1; // it need not wait for the old one's queue any more
        let any = !s.rq.is_empty();
        self.m.wake(Chan::SockW(id));
        if new.is_some_and(|n| old == Peer::Sock(n)) || !any {
            return;
        }
        // What others sent is not for this conversation, and the old partner hears so.
        self.m.empty_queue(id);
        if let Peer::Sock(o) = old {
            if let Some(q) = self.m.socks.get_mut(o).filter(|q| q.peer == Peer::Sock(id)) {
                q.err = Errno::ECONNRESET.0;
                self.m.stir(o);
            }
        }
    }
    /// May message socket `id` send to `to`? One that has a partner hears nobody else.
    pub(super) fn may_send(&self, id: u32, to: u32) -> bool {
        self.m.socks.get(to).is_some_and(|q| q.peer == Peer::None || q.peer == Peer::Sock(id))
    }
}
