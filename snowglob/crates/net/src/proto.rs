//! The language between the worker, which runs guests, and the broker, over a Unix stream socket.
//!
//! A frame is a length (u32, of what follows), a kind (u8), an id (u64) and a body; numbers are little
//! endian. Ids of connections are chosen by the worker, always increasing and never used twice. They must
//! not be the guest's `ConnId`, which repeats after a rewind.
use serde::{Deserialize, Serialize};

pub const BODY_MAX: usize = 1 << 20;
/// Bytes on their way to one server. The guest's kernel stops at 64 KiB.
pub const UNSENT_MAX: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToBroker {
    /// A new session. `policies` are its JSON texts, the oldest ancestor's first, each narrowing the last.
    Session {
        id: u64,
        label: String,
        policies: Vec<String>,
    },
    /// The session is deleted, and its connections and counters with it. Not for one that only sleeps.
    End {
        id: u64,
    },
    Open {
        conn: u64,
        session: u64,
        host: String,
        port: u16,
    },
    Data {
        conn: u64,
        data: Vec<u8>,
    },
    /// The guest sends no more.
    Fin {
        conn: u64,
    },
    /// Cut the connection: its machine was rewound or deleted.
    Cut {
        conn: u64,
    },
    /// The guest closed it, or its process ended. What it sent before still goes out, and then the end; what the server
    /// sends is for nobody.
    Close {
        conn: u64,
    },
    /// The guest took this many bytes.
    Taken {
        conn: u64,
        n: u32,
    },
    /// The guest asked for a name it may not know.
    Denied {
        session: u64,
        name: String,
    },
    /// The machine went back in time; for the audit log.
    Rewind {
        session: u64,
        what: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToWorker {
    /// The first message: the broker works. The certificate is for the guests' bundles, the operator's text
    /// for [`Operator::without_keys`](crate::Operator::without_keys).
    Hello {
        certificate: String,
        operator: String,
    },
    /// The answer to `Session`.
    Ready {
        id: u64,
        error: String,
    },
    /// The answer to `Open`: 0 or an errno.
    Opened {
        conn: u64,
        errno: i32,
    },
    Data {
        conn: u64,
        data: Vec<u8>,
    },
    /// The server sends no more. The guest still can, unless the connection had a secret.
    Fin {
        conn: u64,
    },
    /// The connection is over; the guest gets ECONNRESET.
    Reset {
        conn: u64,
        why: String,
    },
    /// The server's side took this many of the bytes in `Data`. The worker must not have more than [`UNSENT_MAX`]
    /// that wait for this on one connection.
    Sent {
        conn: u64,
        n: u32,
    },
}
/// Of this language; both sides must have the same.
const VERSION: u64 = 2;

/// The other side does not speak this language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Garbled;

#[derive(Serialize, Deserialize)]
struct SessionBody {
    label: String,
    policies: Vec<String>,
}

fn frame(out: &mut Vec<u8>, kind: u8, id: u64, body: &[u8]) {
    out.extend((body.len() as u32 + 9).to_le_bytes());
    out.push(kind);
    out.extend(id.to_le_bytes());
    out.extend_from_slice(body);
}
/// Room for the label of a session: the worker's are a session name of at most 64 bytes and a number.
const LABEL_ROOM: usize = 256;
/// Whether a session with these policies goes into one frame. One that does not cannot be sent: the broker would stop at it.
pub fn session_fits(policies: &[String]) -> bool {
    let b = SessionBody { label: String::new(), policies: policies.to_vec() };
    serde_json::to_vec(&b).is_ok_and(|b| b.len() + LABEL_ROOM <= BODY_MAX)
}
fn text(b: &[u8]) -> Result<String, Garbled> {
    String::from_utf8(b.into()).map_err(|_| Garbled)
}
fn num(b: &[u8]) -> Result<u32, Garbled> {
    Ok(u32::from_le_bytes(b.try_into().map_err(|_| Garbled)?))
}
fn data(out: &mut Vec<u8>, kind: u8, id: u64, d: &[u8]) {
    d.chunks(BODY_MAX).for_each(|c| frame(out, kind, id, c));
}

/// Messages of one direction.
pub trait Message: Sized {
    fn encode(&self, out: &mut Vec<u8>);
    fn parse(kind: u8, id: u64, body: &[u8]) -> Result<Self, Garbled>;
}
impl Message for ToBroker {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            ToBroker::Session { id, label, policies } => {
                let b = SessionBody { label: label.clone(), policies: policies.clone() };
                frame(out, 1, *id, &serde_json::to_vec(&b).expect("strings"));
            }
            ToBroker::End { id } => frame(out, 2, *id, &[]),
            ToBroker::Open { conn, session, host, port } => {
                frame(out, 3, *conn, &[&session.to_le_bytes()[..], &port.to_le_bytes(), host.as_bytes()].concat())
            }
            ToBroker::Data { conn, data: d } => data(out, 4, *conn, d),
            ToBroker::Fin { conn } => frame(out, 5, *conn, &[]),
            ToBroker::Cut { conn } => frame(out, 6, *conn, &[]),
            ToBroker::Close { conn } => frame(out, 10, *conn, &[]),
            ToBroker::Taken { conn, n } => frame(out, 7, *conn, &n.to_le_bytes()),
            ToBroker::Denied { session, name } => frame(out, 8, *session, name.as_bytes()),
            ToBroker::Rewind { session, what } => frame(out, 9, *session, what.as_bytes()),
        }
    }
    fn parse(kind: u8, id: u64, b: &[u8]) -> Result<ToBroker, Garbled> {
        Ok(match kind {
            1 => {
                let s: SessionBody = serde_json::from_slice(b).map_err(|_| Garbled)?;
                ToBroker::Session { id, label: s.label, policies: s.policies }
            }
            2 => ToBroker::End { id },
            3 => {
                let (session, rest) = b.split_first_chunk::<8>().ok_or(Garbled)?;
                let (port, host) = rest.split_first_chunk::<2>().ok_or(Garbled)?;
                ToBroker::Open { conn: id, session: u64::from_le_bytes(*session), host: text(host)?, port: u16::from_le_bytes(*port) }
            }
            4 => ToBroker::Data { conn: id, data: b.into() },
            5 => ToBroker::Fin { conn: id },
            6 => ToBroker::Cut { conn: id },
            10 => ToBroker::Close { conn: id },
            7 => ToBroker::Taken { conn: id, n: num(b)? },
            8 => ToBroker::Denied { session: id, name: text(b)? },
            9 => ToBroker::Rewind { session: id, what: text(b)? },
            _ => return Err(Garbled),
        })
    }
}
impl Message for ToWorker {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            ToWorker::Hello { certificate, operator } => {
                frame(out, 7, VERSION, &serde_json::to_vec(&[certificate, operator]).expect("strings"))
            }
            ToWorker::Ready { id, error } => frame(out, 1, *id, error.as_bytes()),
            ToWorker::Opened { conn, errno } => frame(out, 2, *conn, &errno.to_le_bytes()),
            ToWorker::Data { conn, data: d } => data(out, 3, *conn, d),
            ToWorker::Fin { conn } => frame(out, 4, *conn, &[]),
            ToWorker::Reset { conn, why } => frame(out, 5, *conn, why.as_bytes()),
            ToWorker::Sent { conn, n } => frame(out, 6, *conn, &n.to_le_bytes()),
        }
    }
    fn parse(kind: u8, id: u64, b: &[u8]) -> Result<ToWorker, Garbled> {
        Ok(match kind {
            1 => ToWorker::Ready { id, error: text(b)? },
            2 => ToWorker::Opened { conn: id, errno: num(b)? as i32 },
            3 => ToWorker::Data { conn: id, data: b.into() },
            4 => ToWorker::Fin { conn: id },
            5 => ToWorker::Reset { conn: id, why: text(b)? },
            6 => ToWorker::Sent { conn: id, n: num(b)? },
            7 if id == VERSION => {
                let [certificate, operator] = serde_json::from_slice(b).map_err(|_| Garbled)?;
                ToWorker::Hello { certificate, operator }
            }
            _ => return Err(Garbled),
        })
    }
}

/// Before a body: length, kind, id.
const HEAD: usize = 4 + 9;
/// Kind, id and body.
type Frame<'a> = (u8, u64, &'a [u8]);
/// The first frame in `b`, if all of it is there.
fn first(b: &[u8]) -> Result<Option<Frame<'_>>, Garbled> {
    let Some((len, b)) = b.split_first_chunk::<4>() else { return Ok(None) };
    let len = u32::from_le_bytes(*len) as usize;
    if !(9..=BODY_MAX + 9).contains(&len) {
        return Err(Garbled);
    }
    let Some(b) = b.get(..len) else { return Ok(None) };
    let id = u64::from_le_bytes(b[1..9].try_into().map_err(|_| Garbled)?);
    Ok(Some((b[0], id, &b[9..])))
}

/// Cuts a byte stream into messages.
#[derive(Default)]
pub struct Frames {
    buf: Vec<u8>,
    at: usize,
}
impl Frames {
    pub fn push(&mut self, b: &[u8]) {
        self.buf.drain(..std::mem::take(&mut self.at));
        self.buf.extend_from_slice(b);
    }
    pub fn take<M: Message>(&mut self) -> Result<Option<M>, Garbled> {
        let b = &self.buf[self.at..];
        let Some((kind, id, body)) = first(b)? else { return Ok(None) };
        self.at += HEAD + body.len();
        M::parse(kind, id, body).map(Some)
    }
}

/// Proofs with Kani, for all bytes: see verify/edges/README.md.
#[cfg(kani)]
mod proofs {
    use super::*;
    /// `String::from_utf8` and serde_json are not part of the proof: they answer or refuse, and we only move the answer. Noted
    /// is which bytes were asked for: from where on, and how many.
    static mut ASKED: Option<(usize, usize)> = None;
    fn any_text(b: &[u8]) -> Result<String, Garbled> {
        // SAFETY: one thread.
        unsafe {
            assert!(ASKED.is_none(), "one text in a message");
            ASKED = Some((b.as_ptr() as usize, b.len()));
        }
        kani::any::<bool>().then(String::new).ok_or(Garbled)
    }
    fn no_json<'a, T: Deserialize<'a>>(_: &'a [u8]) -> serde_json::Result<T> {
        unreachable!("only for the kind that is left out")
    }
    /// The first frame is what arrived, cut where its length says, and nothing else is ever an answer: too little is `None`, a length
    /// that is not allowed is refused at once, as waiting for the rest would fill our memory.
    #[kani::proof]
    fn a_frame_lies_in_what_came() {
        const N: usize = 40;
        let b: [u8; N] = kani::any();
        let n: usize = kani::any();
        kani::assume(n <= N);
        let r = first(&b[..n]);
        let len = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
        if n < 4 {
            assert!(r == Ok(None));
        } else if len < 9 || len > BODY_MAX + 9 {
            assert!(r.is_err());
        } else if len > n - 4 {
            assert!(r == Ok(None));
        } else {
            let Ok(Some((kind, id, body))) = r else { panic!("a whole frame is not seen") };
            assert!(kind == b[4] && id == u64::from_le_bytes([b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12]]));
            assert!(body.as_ptr() == b[13..].as_ptr() && body.len() == len - 9);
            kani::cover!(HEAD + body.len() == n);
            kani::cover!(body.is_empty());
        }
        kani::cover!(r == Ok(None) && n == N);
        kani::cover!(r.is_err());
    }
    /// A body of up to 12 bytes and everything a message may be made of.
    struct Body {
        b: [u8; 12],
        n: usize,
        kind: u8,
        id: u64,
    }
    impl Body {
        fn any(json: u8) -> Body {
            let v = Body { b: kani::any(), n: kani::any(), kind: kani::any(), id: kani::any() };
            kani::assume(v.n <= v.b.len() && v.kind != json);
            v
        }
        fn num(&self) -> u32 {
            u32::from_le_bytes([self.b[0], self.b[1], self.b[2], self.b[3]])
        }
        /// The text is the body from byte `at` on, whole.
        fn text(&self, at: usize) -> bool {
            // SAFETY: one thread.
            unsafe { ASKED == Some((self.b.as_ptr() as usize + at, self.n - at)) }
        }
        fn same(&self, d: &[u8]) -> bool {
            let i: usize = kani::any();
            kani::assume(i < self.b.len());
            d.len() == self.n && (i >= self.n || d[i] == self.b[i])
        }
    }
    /// All kinds and bodies, but for the one kind that is JSON: the message has the kind, the number and the words of the frame, and
    /// a body of another length than its kind has is refused.
    #[kani::proof]
    #[kani::stub(text, any_text)]
    #[kani::stub(serde_json::from_slice, no_json)]
    fn any_message_of_the_broker() {
        let v = Body::any(7);
        let r = <ToWorker as Message>::parse(v.kind, v.id, &v.b[..v.n]);
        match &r {
            Ok(ToWorker::Ready { id, .. }) => assert!(v.kind == 1 && *id == v.id && v.text(0)),
            Ok(ToWorker::Opened { conn, errno }) => assert!(v.kind == 2 && *conn == v.id && v.n == 4 && *errno as u32 == v.num()),
            Ok(ToWorker::Data { conn, data }) => assert!(v.kind == 3 && *conn == v.id && v.same(data)),
            Ok(ToWorker::Fin { conn }) => assert!(v.kind == 4 && *conn == v.id),
            Ok(ToWorker::Reset { conn, .. }) => assert!(v.kind == 5 && *conn == v.id && v.text(0)),
            Ok(ToWorker::Sent { conn, n }) => assert!(v.kind == 6 && *conn == v.id && v.n == 4 && *n == v.num()),
            Ok(ToWorker::Hello { .. }) => panic!("left out"),
            Err(Garbled) => assert!(match v.kind {
                2 | 6 => v.n != 4,
                3 | 4 => false,
                1 | 5 => v.text(0),
                _ => true,
            }),
        }
        if r.is_ok() {
            kani::cover!(v.kind == 3 && v.n == 12);
            kani::cover!(v.kind == 6);
        }
        kani::cover!(r.is_err());
        std::mem::forget(r);
    }
    #[kani::proof]
    #[kani::stub(text, any_text)]
    #[kani::stub(serde_json::from_slice, no_json)]
    fn any_message_of_the_worker() {
        let v = Body::any(1);
        let r = <ToBroker as Message>::parse(v.kind, v.id, &v.b[..v.n]);
        let b = &v.b;
        match &r {
            Ok(ToBroker::End { id }) => assert!(v.kind == 2 && *id == v.id),
            Ok(ToBroker::Open { conn, session, port, .. }) => {
                assert!(v.kind == 3 && *conn == v.id && v.n >= 10 && v.text(10));
                assert!(
                    *session == u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
                        && *port == u16::from_le_bytes([b[8], b[9]])
                );
            }
            Ok(ToBroker::Data { conn, data }) => assert!(v.kind == 4 && *conn == v.id && v.same(data)),
            Ok(ToBroker::Fin { conn }) => assert!(v.kind == 5 && *conn == v.id),
            Ok(ToBroker::Cut { conn }) => assert!(v.kind == 6 && *conn == v.id),
            Ok(ToBroker::Close { conn }) => assert!(v.kind == 10 && *conn == v.id),
            Ok(ToBroker::Taken { conn, n }) => assert!(v.kind == 7 && *conn == v.id && v.n == 4 && *n == v.num()),
            Ok(ToBroker::Denied { session, .. }) => assert!(v.kind == 8 && *session == v.id && v.text(0)),
            Ok(ToBroker::Rewind { session, .. }) => assert!(v.kind == 9 && *session == v.id && v.text(0)),
            Ok(ToBroker::Session { .. }) => panic!("left out"),
            Err(Garbled) => assert!(match v.kind {
                2 | 4 | 5 | 6 | 10 => false,
                3 => v.n < 10 || v.text(10),
                7 => v.n != 4,
                8 | 9 => v.text(0),
                _ => true,
            }),
        }
        if r.is_ok() {
            kani::cover!(v.kind == 3 && v.n == 12);
            kani::cover!(v.kind == 10);
        }
        kani::cover!(r.is_err());
        std::mem::forget(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both<M: Message + PartialEq + std::fmt::Debug>(l: Vec<M>) {
        let mut b = Vec::new();
        l.iter().for_each(|m| m.encode(&mut b));
        for step in [1, 7, b.len()] {
            let (mut f, mut got) = (Frames::default(), Vec::new());
            for c in b.chunks(step) {
                f.push(c);
                while let Some(m) = f.take::<M>().unwrap() {
                    got.push(m);
                }
            }
            assert_eq!(got, l);
        }
    }
    #[test]
    fn round_trip() {
        both(vec![
            ToBroker::Session { id: 1, label: "a\"b".into(), policies: vec!["{}".into(), "[".into()] },
            ToBroker::End { id: 2 },
            ToBroker::Open { conn: 3, session: 1, host: "pypi.org".into(), port: 443 },
            ToBroker::Data { conn: 3, data: vec![1, 2, 3] },
            ToBroker::Fin { conn: 3 },
            ToBroker::Cut { conn: 3 },
            ToBroker::Close { conn: 3 },
            ToBroker::Taken { conn: 3, n: 9 },
            ToBroker::Denied { session: 1, name: "x".into() },
            ToBroker::Rewind { session: 1, what: "undo".into() },
        ]);
        both(vec![
            ToWorker::Hello { certificate: "-\n-".into(), operator: "{}".into() },
            ToWorker::Ready { id: 1, error: String::new() },
            ToWorker::Opened { conn: 3, errno: 13 },
            ToWorker::Data { conn: 3, data: vec![0; 100] },
            ToWorker::Fin { conn: 3 },
            ToWorker::Reset { conn: 3, why: "limit".into() },
            ToWorker::Sent { conn: u64::MAX, n: u32::MAX },
        ]);
    }
    #[test]
    fn garbage() {
        for b in [
            &[0u8, 0, 0, 0][..],
            &[8, 0, 0, 0],
            &[255, 255, 255, 255],
            &[9, 0, 0, 0, 99, 0, 0, 0, 0, 0, 0, 0, 0],
            &[10, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 1],
        ] {
            let mut f = Frames::default();
            f.push(b);
            assert_eq!(f.take::<ToBroker>(), Err(Garbled), "{b:?}");
        }
    }
}
