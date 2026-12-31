//! UDP: whole messages, to sockets of this machine and to the host's name server, and the errors that come back.
use super::*;

impl Machine {
    pub fn host_reply(&mut self, query: u64, data: &[u8]) {
        let Some(i) = self.queries.iter().position(|q| q.0 == query) else { return };
        let id = self.queries.remove(i).1;
        self.weigh();
        let (cap, fits) = (self.buf_cap(), self.socks.get(id).is_some_and(|s| self.message_fits(data.len(), s.rq_bytes)));
        let Some(s) = self.socks.get_mut(id) else { return };
        if !fits || s.rq_bytes + data.len() + MSG_COST > cap * 2 {
            return; // UDP drops.
        }
        s.rq_bytes += data.len() + MSG_COST;
        let from = Addr::Inet(as_family(s.family, RESOLVER, 53));
        let way = Way { to: Some((GUEST_IP, s.port()).into()), ttl: 64, ..Way::default() };
        s.rq.push_back(Msg { data: data.to_vec(), from, files: Vec::new(), cred: (0, 0, 0), way, owner: (0, 0) });
        s.rgen += 1;
        self.wake(Chan::SockR(id));
    }
}

impl K<'_> {
    pub(super) fn udp_send(&mut self, id: u32, iov: &Iov, flags: u64, to: Option<&Raw>, ctl: &Ctl) -> Res {
        let len = iov.len();
        self.udp_name(id)?;
        let more = flags & MSG_MORE != 0 || self.s(id)?.flag(17, crate::sockopt::UDP_CORK);
        if len > 65535 {
            return Err(Errno::EMSGSIZE);
        }
        if more && !self.m.message_fits(len, 0) {
            return Err(NOBUFS);
        }
        if let Some(mut c) = self.s_mut(id)?.cork.take() {
            // On an error all that was put together is lost.
            if c.data.len() + len > UDP_MAX {
                self.datagram_too_long(id, c.to, c.from);
                return Err(Errno::EMSGSIZE);
            }
            self.gather_all(iov, &mut c.data)?;
            if more {
                self.s_mut(id)?.cork = Some(c);
            } else {
                self.udp_out(id, *c)?;
            }
            return Ok(len as u64);
        }
        let a = match self.message_to(id, to, len)? {
            Some(a) => a,
            None => self.s(id)?.remote.clone(),
        };
        let Addr::Inet(to) = a else { return Err(Errno::EDESTADDRREQ) };
        // To no address in particular is to where it comes from.
        let to = to_self(to, ctl.src.filter(|i| !any(*i)).or(self.s(id)?.own_ip()));
        let net = self.s(id)?.net;
        let many = if group(to.ip()).is_some() { Some(self.group_way(id, ctl)?) } else { None };
        if many.is_none() {
            self.reach(net, to.ip())?;
            self.by_dev(id, to.ip())?;
        }
        let from = if let Some((_, ip)) = many {
            let s = self.s(id)?;
            as_family(s.family, ip, s.port())
        } else if self.here(net, to.ip()) {
            let mut from = self.my_end(id, to.ip())?;
            if let Some(ip) = ctl.src {
                let to = if from.is_ipv6() { v4(to.ip()).map_or(to.ip(), |i| i.to_ipv6_mapped().into()) } else { plain(to.ip()) };
                from.set_ip(if any(ip) { self.source_from(net, to) } else { ip });
            }
            from
        } else {
            if v4(to.ip()) != Some(RESOLVER) || to.port() != 53 || len > QUERY_MAX {
                return Err(Errno::ENETUNREACH);
            }
            self.bind_out(id)?;
            (GUEST_IP, self.s(id)?.port()).into()
        };
        if len > UDP_MAX {
            self.datagram_too_long(id, to, from);
            return Err(Errno::EMSGSIZE);
        }
        self.may_go(id)?;
        let s = self.s(id)?;
        let seg = ctl.seg.map_or(s.opt(17, crate::sockopt::UDP_SEGMENT).unwrap_or(0) as usize, |s| s as usize);
        let mut way = self.way(s, to, ctl);
        if let Some((dev, _)) = many {
            // The number of hops has an option of its own, and is one at first.
            (way.dev, way.ttl) = (dev, ctl.ttl.unwrap_or(s.opt(0, 33).unwrap_or(1) as u8));
        }
        let mut c = Cork { data: Vec::with_capacity(len), to, from, way, seg };
        self.gather_all(iov, &mut c.data)?;
        if more {
            self.s_mut(id)?.cork = Some(Box::new(c));
        } else {
            self.udp_out(id, c)?;
        }
        Ok(len as u64)
    }
    /// The first thing that sending does to a UDP socket, whatever comes of it: it has a port.
    pub(super) fn udp_name(&mut self, id: u32) -> Result<(), Errno> {
        let s = self.s(id)?;
        if matches!(s.family, INET | INET6) && s.ty == DGRAM && s.bound == 0 {
            self.auto_bind(id)
        } else {
            Ok(())
        }
    }
    fn gather_all(&mut self, iov: &Iov, data: &mut Vec<u8>) -> Result<(), Errno> {
        let len = iov.len();
        if self.gather(iov, 0, len, |p| p.push_to(data))? < len {
            Err(Errno::EFAULT)
        } else {
            Ok(())
        }
    }
    /// UDP_CORK is switched off: what was put together goes.
    pub fn uncork(&mut self, id: u32) -> Result<(), Errno> {
        match self.s_mut(id)?.cork.take() {
            Some(c) => self.udp_out(id, *c),
            None => Ok(()),
        }
    }
    /// A datagram of more than fits: who wants to hear of errors by the queue finds it there too.
    fn datagram_too_long(&mut self, id: u32, to: SocketAddr, from: SocketAddr) {
        self.trouble(id, Trouble { errno: Errno::EMSGSIZE.0, origin: 1, ty: 0, code: 0, info: 65535, to, from, tos: 0, data: Vec::new() });
    }
    fn trouble(&mut self, id: u32, t: Trouble) {
        let fits = self.m.message_fits(t.data.len(), 1);
        let Some(s) = self.m.socks.get_mut(id) else { return };
        // It shares the limit of the receive queue.
        if s.wants_errors(v4(t.to.ip()).is_some())
            && s.errs.iter().map(Trouble::cost).sum::<usize>() + s.rq_bytes + t.cost() <= s.rcvbuf().min(QUEUE_MAX)
        {
            if !fits {
                return;
            }
            s.errs.push_back(t);
            self.m.stir(id);
        }
    }
    fn udp_out(&mut self, id: u32, c: Cork) -> Result<(), Errno> {
        let Cork { data, to, from, way, seg } = c;
        let net = self.s(id)?.net;
        let local = self.here(net, to.ip());
        if data.len() > seg && seg > 0 {
            let mtu = if local || way.dev == LO { 65535 } else { 1500 };
            if seg + 28 > mtu || data.len() > seg * 128 || self.s(id)?.flag(1, 11) {
                return Err(Errno::EINVAL);
            }
        }
        if !local && way.dev == 0 {
            // What was corked for an address of its own may find it gone. Nothing leaves a network of a machine's own.
            if net != 0 {
                return Err(Errno::ENETUNREACH);
            }
            if data.len() > QUERY_MAX || seg > 0 && data.len() > seg {
                return Err(Errno::ENETUNREACH);
            }
            if self.m.queries.len() >= QUERIES_MAX {
                self.m.queries.remove(0);
            }
            let q = self.m.next_query;
            self.m.next_query += 1;
            self.m.queries.push((q, id));
            self.m.emit(Event::Datagram { id: q, to: (RESOLVER, 53).into(), data });
            return Ok(());
        }
        let s = self.s_mut(id)?;
        let (net, back) = (s.net, s.opt(0, 34) != Some(0));
        // The packet leaves our buffer at once, which Linux tells epoll every time.
        s.wgen += 1;
        self.m.wake(Chan::SockW(id));
        if let Some(g) = group(to.ip()) {
            // Nobody hears of it when nobody listens. Without IP_MULTICAST_LOOP only others would get it, and there are none.
            let all = if back { self.m.group_hears(net, way.dev, from, (g, to.port())) } else { Vec::new() };
            self.cpu.icount += self.m.socks.len() as u64 / 2 + ((all.len() * data.len()) as u64 >> crate::kern::COPY_SHIFT);
            for t in all {
                // Each copy takes memory, so what is left is asked for each.
                self.m.weigh();
                self.arrive(t, &data, from, way.clone(), seg)?;
            }
            return Ok(());
        }
        let Some(target) = self.m.lookup(net, LO, DGRAM, from, to) else {
            // Nobody listens, says ICMP. A connected socket hears of it, and one that wants to by its error queue.
            let s = self.s(id)?;
            let (ip, wants) = (from.ip(), s.wants_errors(v4(to.ip()).is_some()));
            let mine = matches!(&s.local, Addr::Inet(l) if any(l.ip()) || l.ip() == ip);
            let heard = match &s.remote {
                Addr::Inet(r) => mine && r.ip() == to.ip() && (r.port() == to.port() || r.port() == 0),
                _ => mine && wants,
            };
            if heard {
                self.trouble(
                    id,
                    Trouble {
                        errno: Errno::ECONNREFUSED.0,
                        origin: 2,
                        ty: 3,
                        code: 3,
                        info: 0,
                        to,
                        from,
                        tos: way.tos,
                        data: data[..data.len().min(520)].to_vec(),
                    },
                );
                self.s_mut(id)?.err = Errno::ECONNREFUSED.0;
                self.m.stir(id);
            }
            return Ok(());
        };
        self.arrive(target, &data, from, way, seg)
    }
    /// A datagram, or several of `seg` bytes each, reaches a socket's queue. What doesn't fit is lost.
    fn arrive(&mut self, target: u32, data: &[u8], from: SocketAddr, mut way: crate::cmsg::Way, mut seg: usize) -> Result<(), Errno> {
        let (now, cap) = (self.wall(), self.m.buf_cap());
        // All parts of a large one count as one queue: they are at most 128, and are weighed before the next.
        let fits = self.m.message_fits(data.len() + MSG_COST * data.len().checked_div(seg).unwrap_or(0), self.s(target)?.rq_bytes);
        let q = self.s_mut(target)?;
        // With very many sockets the queues shrink.
        let limit = if cap < 65536 { q.rcvbuf().min(cap * 2) } else { q.rcvbuf() };
        way.time = now;
        if seg == 0 || data.len() <= seg || q.flag(17, crate::sockopt::UDP_GRO) {
            way.seg = if data.len() > seg { seg as u16 } else { 0 };
            seg = data.len().max(1);
        }
        let mut parts = data.chunks(seg);
        let mut next = if data.is_empty() { Some(&[][..]) } else { parts.next() };
        while let Some(d) = next {
            // One always fits as far as its own limit goes.
            if !fits || q.rq_bytes > 0 && q.rq_bytes + d.len() + MSG_COST > limit {
                q.drops = q.drops.wrapping_add(1);
            } else {
                q.rq_bytes += d.len() + MSG_COST;
                way.drops = q.drops;
                q.rq.push_back(Msg {
                    data: d.to_vec(),
                    from: Addr::Inet(from),
                    files: Vec::new(),
                    cred: NOBODY,
                    way: way.clone(),
                    owner: (0, 0),
                });
            }
            next = parts.next();
        }
        q.rgen += 1;
        self.m.wake(Chan::SockR(target));
        Ok(())
    }
}
