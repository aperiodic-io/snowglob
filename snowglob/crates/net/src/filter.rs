//! What happens to the bytes of an open connection. No sockets here: bytes in, bytes out.
use rustls::{ClientConfig, ClientConnection, ServerConnection};
use std::io::{Read, Write};
use std::sync::Arc;
use zeroize::Zeroizing;

use crate::ca::Ca;
use crate::hello;
use crate::http::{reply, BadResponse, Line, Request, Response};
use crate::policy::Mode;
use crate::{Name, Secret};

/// The connection must be reset, for this reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut(pub &'static str);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// A request that is about to get the key.
    Request(Line),
    /// A request that was turned down.
    Denied(&'static str, Option<Line>),
}

#[derive(Default)]
pub struct Out {
    /// To the server.
    pub up: Vec<u8>,
    pub up_end: bool,
    /// To the guest.
    pub down: Vec<u8>,
    pub down_end: bool,
    pub notes: Vec<Note>,
}

pub enum Filter {
    Raw,
    /// Waiting for a ClientHello for this name.
    Hello(Name, Vec<u8>),
    Http(Box<Http>),
}

impl Filter {
    pub fn new(mode: &Mode, ca: Option<&Ca>, tls: &Arc<ClientConfig>) -> Result<Filter, String> {
        Ok(match mode {
            Mode::Plain => Filter::Raw,
            Mode::Tls(n) => Filter::Hello(n.clone(), Vec::new()),
            Mode::Secret { secret, clear } => {
                let guest = match (clear, ca) {
                    (true, _) => None,
                    (false, None) => return Err("no certificate authority".into()),
                    (false, Some(ca)) => {
                        let mut c =
                            ServerConnection::new(ca.server(&secret.host).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                        // Gets something only once the request is here, so the handshake is over and all of it goes on at once.
                        c.set_buffer_limit(None);
                        Some(c)
                    }
                };
                let name = secret.host.as_str().to_string().try_into().map_err(|_| "bad name")?;
                let mut server = ClientConnection::new(tls.clone(), name).map_err(|e| e.to_string())?;
                // Until the handshake is over it holds what the guest sent, which the broker counts: see `holds`.
                server.set_buffer_limit(None);
                Filter::Http(Box::new(Http::new(secret.clone(), guest, server)))
            }
        })
    }
    /// Bytes the filter wants to send before anybody said anything.
    pub fn start(&mut self, out: &mut Out) -> Result<(), Cut> {
        if let Filter::Http(h) = self {
            h.flush(out)
        } else {
            Ok(())
        }
    }
    /// Nothing may be read from the server yet.
    pub fn deaf(&self) -> bool {
        matches!(self, Filter::Hello(..))
    }
    /// What the guest sent waits in here, so it is not on its way yet.
    pub fn holds(&self) -> bool {
        matches!(self, Filter::Http(h) if !h.over && h.server.is_handshaking())
    }
    pub fn status(&self) -> Option<u16> {
        if let Filter::Http(h) = self {
            h.resp.status
        } else {
            None
        }
    }
    pub fn guest_sent(&mut self, data: &[u8], out: &mut Out) -> Result<(), Cut> {
        match self {
            Filter::Raw => out.up.extend_from_slice(data),
            Filter::Hello(name, buf) => {
                buf.extend_from_slice(data);
                match hello::server_name(buf) {
                    Ok(None) => {}
                    Ok(Some(n)) if Name::parse(&n).as_ref() == Some(name) => {
                        out.up.append(buf);
                        *self = Filter::Raw;
                    }
                    Ok(Some(_)) => return Err(Cut("TLS server name is not the name asked for")),
                    Err(hello::BadHello::NoName) => return Err(Cut("TLS without a server name")),
                    Err(hello::BadHello::TooLong) => return Err(Cut("TLS hello too long")),
                    Err(hello::BadHello::NotTls) => return Err(Cut("not TLS")),
                }
            }
            Filter::Http(h) => return h.guest_sent(data, out),
        }
        Ok(())
    }
    pub fn guest_end(&mut self, out: &mut Out) -> Result<(), Cut> {
        match self {
            Filter::Raw => out.up_end = true,
            Filter::Hello(..) => return Err(Cut("closed before the TLS hello")),
            // The answer may still be on its way.
            Filter::Http(_) => {}
        }
        Ok(())
    }
    pub fn server_sent(&mut self, data: &[u8], out: &mut Out) -> Result<(), Cut> {
        match self {
            Filter::Raw => out.down.extend_from_slice(data),
            Filter::Hello(..) => return Err(Cut("server spoke before the TLS hello")),
            Filter::Http(h) => return h.server_sent(data, out),
        }
        Ok(())
    }
    pub fn server_end(&mut self, out: &mut Out) -> Result<(), Cut> {
        match self {
            Filter::Raw => out.down_end = true,
            Filter::Hello(..) => return Err(Cut("server closed before the TLS hello")),
            Filter::Http(h) if h.over => {}
            Filter::Http(h) => {
                h.fail(502, "the server closed the connection")?;
                return h.flush(out);
            }
        }
        Ok(())
    }
}

/// Hand `data` to `take`, piece by piece, until there is no more, or `take` says no or leaves all of it: rustls takes nothing after the
/// other side has said that it is done, and what comes then is for nobody. Proven below: each round has less to do than the one before.
fn feed<E>(mut data: &[u8], mut take: impl FnMut(&mut &[u8]) -> Result<bool, E>) -> Result<(), E> {
    while !data.is_empty() {
        let had = data.len();
        if !take(&mut data)? || data.len() >= had {
            break;
        }
    }
    Ok(())
}
#[cfg(kani)]
mod proofs {
    use super::feed;
    const N: usize = 6;
    /// Whatever `take` leaves, takes or answers, it is asked at most as often as there are bytes. The bound on the rounds is part of the proof:
    /// Kani refuses a loop that could go on.
    #[kani::proof]
    #[kani::unwind(8)]
    fn feeding_ends() {
        let b = [0u8; N];
        let n: usize = kani::any();
        kani::assume(n <= N);
        let (mut rounds, mut left, mut last) = (0, n, None);
        let r = feed(&b[..n], |d| {
            assert!(!d.is_empty() && d.len() == left, "nothing is given twice, and nothing is left out");
            assert!(matches!(last, None | Some(Ok(true))), "it is asked again after a no");
            rounds += 1;
            left = kani::any();
            kani::assume(left <= d.len());
            *d = &d[d.len() - left..];
            last = Some(if kani::any() { Ok(kani::any()) } else { Err(()) });
            last.unwrap()
        });
        assert!(rounds <= n && (n == 0 || rounds > 0));
        assert!(r.is_err() == (last == Some(Err(()))), "an error comes out, and no other");
        kani::cover!(rounds == N && r.is_ok() && left == 0);
        kani::cover!(rounds == 1 && r.is_ok() && left == N, "it took nothing");
        kani::cover!(r.is_err());
    }
}

/// TLS with the guest (unless it uses http://), TLS with the server, and one request between them.
pub struct Http {
    guest: Option<ServerConnection>,
    /// For the guest when there is no TLS.
    clear: Vec<u8>,
    server: ClientConnection,
    req: Request,
    resp: Response,
    /// The guest got the start of a response.
    answered: bool,
    /// Everything for the guest has been produced.
    over: bool,
    noted: bool,
}
impl Http {
    fn new(s: Arc<Secret>, guest: Option<ServerConnection>, server: ClientConnection) -> Http {
        Http {
            guest,
            clear: Vec::new(),
            server,
            req: Request::new(s.clone()),
            resp: Response::new(s),
            answered: false,
            over: false,
            noted: false,
        }
    }
    fn tell_guest(&mut self, b: &[u8]) {
        match &mut self.guest {
            // Without a buffer limit this cannot fail.
            Some(c) => drop(c.writer().write_all(b)),
            None => self.clear.extend_from_slice(b),
        }
    }
    /// End with an error message if there is still room for one.
    fn fail(&mut self, status: u16, why: &'static str) -> Result<(), Cut> {
        if self.answered {
            return Err(Cut(why));
        }
        self.answered = true;
        self.over = true;
        self.tell_guest(&reply(status, why));
        Ok(())
    }
    fn guest_sent(&mut self, data: &[u8], out: &mut Out) -> Result<(), Cut> {
        let mut plain = Vec::new();
        match &mut self.guest {
            None => plain.extend_from_slice(data),
            Some(c) => feed(data, |data| {
                if c.read_tls(data).is_err() || c.process_new_packets().is_err() {
                    let _ = c.write_tls(&mut out.down); // the alert
                    return Err(Cut("TLS with the guest failed (does it trust the snowglob certificate?)"));
                }
                let _ = c.reader().read_to_end(&mut plain); // ends in WouldBlock
                Ok(true)
            })?,
        }
        if !self.over && !plain.is_empty() {
            let mut req = Zeroizing::new(Vec::new());
            let r = self.req.push(&plain, &mut req);
            match r {
                Ok(()) => {
                    if let (false, false, Some(l)) = (self.noted, req.is_empty(), &self.req.line) {
                        self.noted = true;
                        self.resp.no_body = l.method == "HEAD";
                        out.notes.push(Note::Request(l.clone()));
                    }
                    let _ = self.server.writer().write_all(&req);
                    if std::mem::take(&mut self.req.expects) {
                        self.tell_guest(b"HTTP/1.1 100 Continue\r\n\r\n");
                    }
                }
                Err(d) => {
                    out.notes.push(Note::Denied(d.1, self.req.line.clone()));
                    self.fail(d.0, d.1)?;
                }
            }
        }
        self.flush(out)
    }
    fn server_sent(&mut self, data: &[u8], out: &mut Out) -> Result<(), Cut> {
        if !self.over {
            feed(data, |data| self.server_part(data, out))?;
        }
        self.flush(out)
    }
    /// Whether more may follow.
    fn server_part(&mut self, data: &mut &[u8], out: &mut Out) -> Result<bool, Cut> {
        let state = match self.server.read_tls(data) {
            Ok(_) => self.server.process_new_packets(),
            Err(_) => return Err(Cut("TLS with the server failed")),
        };
        let mut plain = Vec::new();
        let _ = self.server.reader().read_to_end(&mut plain);
        let closed = match state {
            Ok(s) => s.peer_has_closed(),
            Err(e) => {
                let _ = self.server.write_tls(&mut out.up); // the alert
                let why = if matches!(e, rustls::Error::InvalidCertificate(_)) {
                    "the server's certificate is not valid"
                } else {
                    "TLS with the server failed"
                };
                self.fail(502, why)?;
                return Ok(false);
            }
        };
        if !plain.is_empty() && !self.noted {
            // The guest may not even have begun its handshake: this would only pile up.
            return Err(Cut("the server spoke before the request"));
        }
        let mut down = Vec::new();
        let mut r = self.resp.push(&plain, &mut down);
        if r.is_ok() && closed {
            r = self.resp.finish(&mut down);
        }
        self.over = r.is_ok() && self.resp.done();
        match r {
            Ok(()) => {}
            Err(BadResponse::Leak) => {
                out.notes.push(Note::Denied("the response contains the secret", self.req.line.clone()));
                self.fail(502, "the response contains the secret")?;
                return Ok(false);
            }
            Err(BadResponse::Unseen) => {
                const WHY: &str = "the response is compressed or a part, so it cannot be searched for the secret";
                out.notes.push(Note::Denied(WHY, self.req.line.clone()));
                self.fail(502, WHY)?;
                return Ok(false);
            }
            Err(BadResponse::Unread) => {
                const WHY: &str = "the response holds an escape too long to read, so it cannot be searched for the secret";
                out.notes.push(Note::Denied(WHY, self.req.line.clone()));
                self.fail(502, WHY)?;
                return Ok(false);
            }
            Err(BadResponse::Malformed) => {
                self.fail(502, "bad response from the server")?;
                return Ok(false);
            }
        }
        self.answered |= !down.is_empty();
        self.tell_guest(&down);
        Ok(!self.over)
    }
    fn flush(&mut self, out: &mut Out) -> Result<(), Cut> {
        while self.server.wants_write() && !self.over {
            self.server.write_tls(&mut out.up).map_err(|_| Cut("TLS with the server failed"))?;
        }
        let mut ready = true;
        match &mut self.guest {
            None => out.down.append(&mut self.clear),
            Some(c) => {
                ready = !c.is_handshaking();
                if self.over && ready {
                    c.send_close_notify();
                }
                while c.wants_write() {
                    c.write_tls(&mut out.down).map_err(|_| Cut("TLS with the guest failed"))?;
                }
            }
        }
        out.down_end |= self.over && ready;
        Ok(())
    }
}
