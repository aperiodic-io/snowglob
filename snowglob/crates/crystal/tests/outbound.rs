//! Outbound connections with a scripted host: no sockets, no network.
mod common;
use common::*;
use snowglob_crystal::*;
use std::sync::atomic::AtomicBool;

/// The guest program with `argv[1]` choosing what it does; None if there is no cross compiler.
fn machine(what: &str, outbound: bool) -> Option<Machine> {
    let bin = build("outbound")?;
    let mut m = common::machine(&bin);
    let _ = std::fs::remove_file(bin);
    m.set_outbound(outbound);
    m.spawn(spawn(&["/t", what])).unwrap();
    Some(m)
}
/// Run until nothing is runnable, without skipping time. Output so far and other events.
fn go(m: &mut Machine) -> (String, Vec<Event>) {
    let mut vm = Vm::new(unsafe { snowglob_flake::at_rest(|| m.clone()) });
    let (mut out, mut evs) = (String::new(), vec![]);
    loop {
        let r = vm.run(1 << 40, &AtomicBool::new(false));
        for e in vm.m.events() {
            match e {
                Event::Output { data, .. } => out.push_str(&String::from_utf8(data).unwrap()),
                e => evs.push(e),
            }
        }
        if matches!(r, Run::Idle { .. }) {
            *m = vm.m;
            return (out, evs);
        }
    }
}
/// The connection the guest has just asked for.
fn dialed(evs: &[Event], to: &str) -> ConnId {
    match evs {
        [Event::Dial { conn, addr }] => {
            assert_eq!(addr.to_string(), to);
            *conn
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn off_means_unreachable() {
    let Some(mut m) = machine("blocking", false) else { return };
    let (out, evs) = go(&mut m);
    assert_eq!(out, "connect ENETUNREACH\n");
    assert!(matches!(evs[..], [Event::Exit { .. }]), "{evs:?}");
}
#[test]
fn blocking_connect_and_exchange() {
    let Some(mut m) = machine("blocking", true) else { return };
    let (out, evs) = go(&mut m);
    let c = dialed(&evs, "198.18.0.1:443");
    assert_eq!(out, "");
    let mut m = reload(&m);
    m.dialed(c, 0);
    let (out, evs) = go(&mut m);
    assert_eq!(out, "connect ok\npeer 198.18.0.1:443\nself 10.0.2.15\n");
    assert_eq!(evs, [Event::ConnData { conn: c, data: b"hello".into() }]);
    assert_eq!(m.conn_send(c, b"world"), 5);
    m.conn_shutdown(c);
    let (out, evs) = go(&mut m);
    assert_eq!(out, "read world\nread 0\n");
    assert_eq!(evs[..2], [Event::ConnClosed { conn: c }, Event::ConnGone { conn: c }]);
    assert_eq!(m.clients(), 0);
}
#[test]
fn errors_reach_connect() {
    for (errno, name) in [(13, "EACCES"), (111, "ECONNREFUSED"), (110, "ETIMEDOUT"), (113, "EHOSTUNREACH")] {
        let Some(mut m) = machine("blocking", true) else { return };
        let c = dialed(&go(&mut m).1, "198.18.0.1:443");
        m.dialed(c, errno);
        assert_eq!(go(&mut m).0, format!("connect {name}\n"));
        m.dialed(c, 0); // too late: no effect
        assert_eq!(m.clients(), 0);
    }
}
#[test]
fn nonblocking_connect() {
    for (errno, want) in
        [(0, "poll OUT\nSO_ERROR 0\nconnect ok\nconnect EISCONN\n"), (111, "poll IN OUT ERR HUP RDHUP\nSO_ERROR ECONNREFUSED\n")]
    {
        let Some(mut m) = machine("poll", true) else { return };
        let (out, evs) = go(&mut m);
        assert_eq!(out, "connect EINPROGRESS\nconnect EALREADY\nsend EAGAIN\nSO_ERROR 0\npeer ENOTCONN\n");
        let c = dialed(&evs, "198.18.0.1:443");
        let mut m = reload(&m);
        m.dialed(c, errno);
        assert_eq!(go(&mut m).0, want);
    }
}
/// What docs/NETWORK.md says a restored or forked machine sees.
#[test]
fn reset_after_a_rewind() {
    let Some(mut m) = machine("reader", true) else { return };
    let c = dialed(&go(&mut m).1, "198.18.0.1:443");
    let pending = unsafe { snowglob_flake::at_rest(|| m.clone()) };
    m.dialed(c, 0);
    assert_eq!(go(&mut m).0, "connect ok\nwaiting\n");
    // Blocked in read.
    let mut fork = unsafe { snowglob_flake::at_rest(|| m.clone()) };
    fork.conn_reset(c);
    assert_eq!(go(&mut fork).0, "read ECONNRESET\npoll IN OUT HUP RDHUP\nread 0\nsend EPIPE\n");
    // Bytes that had arrived are still there.
    let mut fork = unsafe { snowglob_flake::at_rest(|| m.clone()) };
    fork.conn_send(c, b"abc");
    fork.conn_reset(c);
    assert_eq!(go(&mut fork).0, "read abc\nread ECONNRESET\npoll IN OUT HUP RDHUP\nread 0\nsend EPIPE\n");
    // Still connecting.
    let mut fork = pending;
    fork.conn_reset(c);
    assert_eq!(go(&mut fork).0, "connect ECONNRESET\n");
    // The original does not notice.
    m.conn_send(c, b"xyz");
    assert_eq!(go(&mut m).0, "read xyz\n");
}
#[test]
fn reset_before_a_write() {
    let Some(mut m) = machine("writer", true) else { return };
    let c = dialed(&go(&mut m).1, "198.18.0.1:443");
    m.dialed(c, 0);
    assert_eq!(go(&mut m).0, "connect ok\n");
    m.conn_reset(c);
    let wake = m.now() + 2_000_000_000;
    m.advance_to(wake);
    assert_eq!(go(&mut m).0, "poll IN OUT ERR HUP RDHUP\nsend ECONNRESET\nsend EPIPE\n");
}
#[test]
fn dns_datagrams_and_nothing_else() {
    let Some(mut m) = machine("dns", true) else { return };
    let (out, evs) = go(&mut m);
    assert_eq!(out, "udp connect 198.18.0.1 ok self 10.0.2.15\nudp connect 8.8.8.8 ENETUNREACH\nsend 198.18.0.1:443 ENETUNREACH\nsend 10.0.2.3:54 ENETUNREACH\nsend 600 bytes ENETUNREACH\n");
    let [Event::Datagram { id, to, data }] = &evs[..] else { panic!("{evs:?}") };
    assert_eq!((to.to_string(), &data[..]), ("10.0.2.3:53".into(), &b"question"[..]));
    let mut m = reload(&m);
    m.reply(*id, b"answer");
    m.reply(*id, b"twice");
    m.reply(99, b"nobody asked");
    assert_eq!(go(&mut m).0, "answer from 10.0.2.3:53\nrecv EAGAIN\n");
}
#[test]
fn closing_while_connecting() {
    let Some(mut m) = machine("giveup", true) else { return };
    let (out, evs) = go(&mut m);
    assert_eq!(out, "connect EINPROGRESS\n");
    assert!(matches!(evs[..], [Event::Dial { conn: a, .. }, Event::ConnGone { conn: b }, Event::Exit { .. }] if a == b), "{evs:?}");
    m.dialed(1, 0);
    assert_eq!(m.clients(), 0);
}

/// A network of a machine's own has no way out, whether or not the machine has one: also not for a datagram that was put
/// together for an address of its own, which is gone when it is sent, to where the host's name server is.
#[test]
fn a_corked_datagram_does_not_leave_a_network_of_its_own() {
    let Some(bin) = build("corked") else { return };
    for (outbound, more) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut m = common::machine(&bin);
        m.set_outbound(outbound);
        m.spawn(spawn(if more { &["/t", "more"] } else { &["/t"] })).unwrap();
        let (out, evs) = go(&mut m);
        let sent = if more { "send 0\nmove 0\nlast 101\n" } else { "cork 0\nsend 0\nmove 0\nuncork 101\n" };
        assert_eq!(out, format!("up 0\nadd 0\n{sent}"), "outbound {outbound}");
        assert!(matches!(evs[..], [Event::Exit { .. }]), "outbound {outbound}: {evs:?}");
    }
    let _ = std::fs::remove_file(bin);
}
