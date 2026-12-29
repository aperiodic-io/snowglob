use std::collections::VecDeque;
use std::net::TcpStream;
use std::sync::Mutex;

/// A port for a server that starts later. Below the range from which the host gives out ports by itself, and never the same
/// twice: otherwise a service of a server in another test can take it in between, and this test talks to that one.
/// Also not in two runs at once: each takes 50 ports at a time by a name that only one can have, in the same network and as long as it
/// lives. The last 2,000 stay taken.
pub fn free_port() -> u16 {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener};
    static MINE: Mutex<(VecDeque<UnixListener>, u32)> = Mutex::new((VecDeque::new(), 0));
    let mut g = MINE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if g.1.is_multiple_of(50) {
            let mut block = if g.0.is_empty() { std::process::id() } else { g.1 / 50 };
            let name = loop {
                block = block % 400 + 1;
                if let Ok(l) = UnixListener::bind_addr(&SocketAddr::from_abstract_name(format!("snowglob-test-ports-{block}")).unwrap()) {
                    break l;
                }
            };
            g.0.push_back(name);
            if g.0.len() > 40 {
                g.0.pop_front();
            }
            g.1 = (block - 1) * 50;
        }
        let port = 12_000 + g.1 as u16;
        g.1 += 1;
        // By asking who is there: a listener made to find out can live on for a moment in a child that another test starts.
        if TcpStream::connect(("127.0.0.1", port)).is_err() {
            return port;
        }
    }
}
