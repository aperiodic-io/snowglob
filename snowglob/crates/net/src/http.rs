//! Adds the key to one HTTP/1.1 request, and keeps it out of the response.
//!
//! The request is parsed strictly and written anew, so what the server reads is what we judged. Each
//! connection carries one request; the server is told to close, and there is nothing to smuggle into.
use std::sync::Arc;
use zeroize::Zeroizing;

use crate::leak::{Leak, Search};
use crate::secret::{token, Secret};

const HEAD_MAX: usize = 32 << 10;
const HEADERS_MAX: usize = 100;

/// Why a request was turned down; goes to the guest and to the audit log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deny(pub u16, pub &'static str);
const fn bad(why: &'static str) -> Deny {
    Deny(400, why)
}

#[derive(Debug, PartialEq, Eq)]
enum St {
    Head,
    /// Bytes left of a body with a known length.
    Body(u64),
    ChunkSize,
    /// Bytes left of a chunk.
    Chunk(u64),
    ChunkEnd,
    LastEnd,
    Done,
}

/// What the request was, for the audit log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub method: String,
    /// Without the query, which often holds personal data.
    pub path: String,
}

pub struct Request {
    secret: Arc<Secret>,
    st: St,
    buf: Vec<u8>,
    pub line: Option<Line>,
    /// The client waits for "100 Continue" before it sends the body.
    pub expects: bool,
}
impl Request {
    pub fn new(secret: Arc<Secret>) -> Request {
        Request { secret, st: St::Head, buf: Vec::new(), line: None, expects: false }
    }
    /// Take bytes from the guest and append what the server may see. After an error nothing more may be sent.
    pub fn push(&mut self, data: &[u8], out: &mut Zeroizing<Vec<u8>>) -> Result<(), Deny> {
        if self.st == St::Done {
            return Ok(()); // A second request on this connection is ignored, as after any "close".
        }
        self.buf.extend_from_slice(data);
        loop {
            match self.st {
                St::Head => {
                    let end = self.buf.windows(4).position(|w| w == b"\r\n\r\n");
                    if end.unwrap_or(self.buf.len()) > HEAD_MAX {
                        return Err(Deny(431, "request head too large"));
                    }
                    let Some(end) = end else { return Ok(()) };
                    let head: Vec<u8> = self.buf.drain(..end + 4).collect();
                    self.head(&head[..end], out)?;
                }
                St::Body(left) | St::Chunk(left) => {
                    let n = left.min(self.buf.len() as u64) as usize;
                    if n == 0 {
                        return Ok(());
                    }
                    let (left, chunked) = (left - n as u64, matches!(self.st, St::Chunk(_)));
                    if chunked {
                        out.extend(format!("{n:x}\r\n").bytes());
                    }
                    out.extend(self.buf.drain(..n));
                    if chunked {
                        out.extend(b"\r\n");
                    }
                    self.st = match (chunked, left) {
                        (true, 0) => St::ChunkEnd,
                        (true, l) => St::Chunk(l),
                        (false, 0) => St::Done,
                        (false, l) => St::Body(l),
                    };
                }
                St::ChunkSize => {
                    let Some(end) = self.buf.iter().position(|c| *c == b'\n') else {
                        return if self.buf.len() > 10 { Err(bad("bad chunk size")) } else { Ok(()) };
                    };
                    let l: Vec<u8> = self.buf.drain(..=end).collect();
                    let hex = l.strip_suffix(b"\r\n").filter(|h| (1..=8).contains(&h.len()) && h.iter().all(u8::is_ascii_hexdigit));
                    let size = hex.and_then(|h| u64::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).ok_or(bad("bad chunk size"))?;
                    self.st = if size == 0 { St::LastEnd } else { St::Chunk(size) };
                }
                St::ChunkEnd | St::LastEnd => {
                    if self.buf.len() < 2 {
                        return Ok(());
                    }
                    if self.buf.drain(..2).as_slice() != b"\r\n" {
                        return Err(bad("bad chunk end, or trailers"));
                    }
                    if self.st == St::LastEnd {
                        out.extend(b"0\r\n\r\n");
                        self.st = St::Done;
                    } else {
                        self.st = St::ChunkSize;
                    }
                }
                St::Done => {
                    self.buf.clear();
                    return Ok(());
                }
            }
        }
    }
    fn head(&mut self, head: &[u8], out: &mut Zeroizing<Vec<u8>>) -> Result<(), Deny> {
        let mut lines = split_lines(head).ok_or(bad("line end is not CR LF"))?.into_iter();
        let first = lines.next().and_then(|l| std::str::from_utf8(l).ok()).ok_or(bad("bad request line"))?;
        let mut f = first.split(' ');
        let (Some(method), Some(target), Some("HTTP/1.1"), None) = (f.next(), f.next(), f.next(), f.next()) else {
            return Err(bad("bad request line"));
        };
        if method.is_empty() || !method.bytes().all(|c| c.is_ascii_uppercase()) {
            return Err(bad("bad method"));
        }
        if !target.starts_with('/') || !target.bytes().all(|c| (0x21..0x7f).contains(&c)) {
            return Err(bad("bad request target"));
        }
        let path = target.split_once('?').map_or(target, |p| p.0);
        self.line = Some(Line { method: method.into(), path: path.chars().take(200).collect() });
        self.secret.permits(method, target).map_err(|w| Deny(403, w))?;

        let ruled = self.secret.ruled();
        let mut keep = Vec::new();
        let (mut host, mut length, mut chunked, mut hop) = (None, None, false, Vec::new());
        for l in lines {
            if keep.len() >= HEADERS_MAX {
                return Err(Deny(431, "too many headers"));
            }
            let colon = l.iter().position(|c| *c == b':').ok_or(bad("bad header"))?;
            let (name, value) = (&l[..colon], l[colon + 1..].trim_ascii());
            // This also refuses folded lines and a space before the colon.
            if !token(name) || value.iter().any(|c| (*c < 0x20 && *c != b'\t') || *c == 0x7f) {
                return Err(bad("bad header"));
            }
            let name = String::from_utf8_lossy(name).to_ascii_lowercase();
            match &*name {
                "host" => {
                    if host.replace(value).is_some() {
                        return Err(bad("two Host headers"));
                    }
                }
                "content-length" => {
                    let n =
                        std::str::from_utf8(value).ok().filter(|v| (1..=15).contains(&v.len()) && v.bytes().all(|c| c.is_ascii_digit()));
                    if length.replace(n.and_then(|v| v.parse::<u64>().ok()).ok_or(bad("bad Content-Length"))?).is_some() {
                        return Err(bad("two Content-Length headers"));
                    }
                }
                "transfer-encoding" => {
                    if chunked || !value.eq_ignore_ascii_case(b"chunked") {
                        return Err(bad("bad Transfer-Encoding"));
                    }
                    chunked = true;
                }
                "connection" => {
                    hop.extend(value.split(|c| *c == b',').map(|t| String::from_utf8_lossy(t.trim_ascii()).to_ascii_lowercase()))
                }
                "expect" => {
                    if !value.eq_ignore_ascii_case(b"100-continue") {
                        return Err(Deny(417, "unknown expectation"));
                    }
                    self.expects = true;
                }
                "upgrade" | "keep-alive" | "te" | "trailer" | "accept-encoding" | "http2-settings" => {}
                // Two parts of an answer could each hold a part of the key.
                "range" | "if-range" | "request-range" => {}
                n if n.starts_with("proxy-") => {}
                // With these, some servers take another method or path than the one that was allowed. Some read `_` as `-`.
                n if ruled && OVERRIDES.contains(&&*n.replace('_', "-")) => {
                    return Err(Deny(403, "header that changes the method or path"));
                }
                // Some servers read `_` as `-`, and take whichever comes first.
                n if n.replace('_', "-") == self.secret.header.replace('_', "-") => {}
                _ => keep.push((name, value)),
            }
        }
        if length.is_some() && chunked {
            return Err(bad("both Content-Length and Transfer-Encoding"));
        }
        let host = std::str::from_utf8(host.ok_or(bad("no Host header"))?).unwrap_or("").to_ascii_lowercase();
        let (name, port) = host.split_once(':').unwrap_or((&host, "443"));
        if name != self.secret.host.as_str() || !(port == "443" || port == "80" || port == self.secret.port.to_string()) {
            return Err(Deny(403, "Host header is for another host"));
        }
        // Nothing the client named in Connection may be forwarded; our own headers are added after that.
        keep.retain(|(n, _)| !hop.contains(n));

        out.extend(format!("{method} {target} HTTP/1.1\r\nhost: {name}").bytes());
        if self.secret.port != 443 {
            out.extend(format!(":{}", self.secret.port).bytes());
        }
        out.extend(b"\r\n");
        for (n, v) in keep {
            out.extend(n.bytes().chain(*b": "));
            out.extend(v.iter().chain(b"\r\n"));
        }
        out.extend(self.secret.header.bytes().chain(*b": ").chain(self.secret.value.bytes()));
        // Uncompressed, so that the response can be searched.
        out.extend(b"\r\naccept-encoding: identity\r\nconnection: close\r\n");
        self.st = match length {
            _ if chunked => {
                out.extend(b"transfer-encoding: chunked\r\n");
                St::ChunkSize
            }
            Some(n) => {
                out.extend(format!("content-length: {n}\r\n").bytes());
                if n == 0 {
                    St::Done
                } else {
                    St::Body(n)
                }
            }
            None => St::Done,
        };
        self.expects &= self.st != St::Done;
        out.extend(b"\r\n");
        Ok(())
    }
}

/// Lines that end in CR LF; `None` if a CR or LF stands anywhere else.
fn split_lines(b: &[u8]) -> Option<Vec<&[u8]>> {
    let v: Vec<&[u8]> = b.split(|c| *c == b'\n').collect();
    let last = v.len() - 1;
    let v: Option<Vec<&[u8]>> = v.into_iter().enumerate().map(|(i, l)| if i < last { l.strip_suffix(b"\r") } else { Some(l) }).collect();
    v.filter(|v| !v.iter().any(|l| l.contains(&b'\r')))
}

/// Why a response does not go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadResponse {
    Leak,
    Malformed,
    /// It may hold the key where we do not see it.
    Unseen,
    /// It holds a way of writing too long to read to its end, which may stand for the key.
    Unread,
}
impl From<Leak> for BadResponse {
    fn from(l: Leak) -> BadResponse {
        match l {
            Leak::Key => BadResponse::Leak,
            Leak::Unread => BadResponse::Unread,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rs {
    Head,
    /// Bytes left of a body with a known length.
    Body(u64),
    /// The end of the connection is the end of the body.
    Rest,
    ChunkSize,
    Chunk(u64),
    ChunkEnd,
    Trailers,
    Done,
}

/// Reads a response as the guest's client will, and searches what that gets: the head, and the body without its chunks.
pub struct Response {
    secret: Arc<Secret>,
    st: Rs,
    /// What of the framing is not complete yet.
    buf: Vec<u8>,
    search: Search,
    chunked: bool,
    trailers: usize,
    /// The request was HEAD: there is no body, whatever the head says.
    pub no_body: bool,
    pub status: Option<u16>,
}
impl Response {
    pub fn new(secret: Arc<Secret>) -> Response {
        let (buf, search) = Default::default();
        Response { secret, st: Rs::Head, buf, search, chunked: false, trailers: 0, no_body: false, status: None }
    }
    pub fn done(&self) -> bool {
        self.st == Rs::Done
    }
    /// Take bytes from the server and append what the guest may see.
    pub fn push(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<(), BadResponse> {
        self.buf.extend_from_slice(data);
        loop {
            match self.st {
                Rs::Head => {
                    let end = self.buf.windows(4).position(|w| w == b"\r\n\r\n");
                    if end.unwrap_or(self.buf.len()) > 2 * HEAD_MAX {
                        return Err(BadResponse::Malformed);
                    }
                    let Some(end) = end else { return Ok(()) };
                    let head: Vec<u8> = self.buf.drain(..end + 4).collect();
                    self.head(&head[..end], out)?;
                }
                Rs::Body(left) | Rs::Chunk(left) => {
                    let n = left.min(self.buf.len() as u64) as usize;
                    if n == 0 {
                        return Ok(());
                    }
                    let b: Vec<u8> = self.buf.drain(..n).collect();
                    let b = self.search.push(&self.secret.needles, &b)?;
                    self.pass(b, out);
                    let chunk = matches!(self.st, Rs::Chunk(_));
                    self.st = match left - n as u64 {
                        0 if chunk => Rs::ChunkEnd,
                        0 => {
                            self.over(out);
                            return Ok(());
                        }
                        l if chunk => Rs::Chunk(l),
                        l => Rs::Body(l),
                    };
                }
                Rs::Rest => {
                    let b = self.search.push(&self.secret.needles, &std::mem::take(&mut self.buf))?;
                    self.pass(b, out);
                    return Ok(());
                }
                Rs::ChunkSize | Rs::ChunkEnd | Rs::Trailers => {
                    let Some(l) = self.line()? else { return Ok(()) };
                    match self.st {
                        Rs::ChunkSize => {
                            let hex = l.split(|c| *c == b';').next().unwrap_or(b"").trim_ascii_end();
                            let ok = (1..=15).contains(&hex.len()) && hex.iter().all(u8::is_ascii_hexdigit);
                            let n = ok.then(|| u64::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()).flatten();
                            self.st = match n.ok_or(BadResponse::Malformed)? {
                                0 => Rs::Trailers,
                                n => Rs::Chunk(n),
                            };
                        }
                        Rs::ChunkEnd if l.is_empty() => self.st = Rs::ChunkSize,
                        Rs::ChunkEnd => return Err(BadResponse::Malformed),
                        // Nobody needs these, and they are one more place for a key.
                        _ if l.is_empty() => {
                            self.over(out);
                            return Ok(());
                        }
                        _ => {
                            self.trailers += l.len();
                            if self.trailers > HEAD_MAX {
                                return Err(BadResponse::Malformed);
                            }
                        }
                    }
                }
                Rs::Done => {
                    self.buf.clear();
                    return Ok(());
                }
            }
        }
    }
    /// The server has sent everything.
    pub fn finish(&mut self, out: &mut Vec<u8>) -> Result<(), BadResponse> {
        match self.st {
            Rs::Done => Ok(()),
            Rs::Rest => {
                self.over(out);
                Ok(())
            }
            // The guest must not take a part for the whole.
            _ => Err(BadResponse::Malformed),
        }
    }
    /// The next line of the framing.
    fn line(&mut self) -> Result<Option<Vec<u8>>, BadResponse> {
        match self.buf.iter().position(|c| *c == b'\n') {
            Some(end) if end <= HEAD_MAX => {
                let mut l: Vec<u8> = self.buf.drain(..=end).collect();
                l.pop();
                if l.pop() == Some(b'\r') && !l.contains(&b'\r') {
                    Ok(Some(l))
                } else {
                    Err(BadResponse::Malformed)
                }
            }
            None if self.buf.len() <= HEAD_MAX => Ok(None),
            _ => Err(BadResponse::Malformed),
        }
    }
    fn pass(&self, b: Vec<u8>, out: &mut Vec<u8>) {
        if self.chunked && !b.is_empty() {
            out.extend(format!("{:x}\r\n", b.len()).bytes());
            out.extend(b);
            out.extend(b"\r\n");
        } else {
            out.extend(b);
        }
    }
    fn over(&mut self, out: &mut Vec<u8>) {
        let b = self.search.end();
        self.pass(b, out);
        if self.chunked {
            out.extend(b"0\r\n\r\n");
        }
        self.st = Rs::Done;
    }
    fn head(&mut self, head: &[u8], out: &mut Vec<u8>) -> Result<(), BadResponse> {
        // It is here as a whole, so a start of the key at its end is none.
        Search::default().push(&self.secret.needles, head)?;
        let lines = split_lines(head).ok_or(BadResponse::Malformed)?;
        let l = lines[0];
        let status =
            l.starts_with(b"HTTP/1.").then(|| l.get(9..12)).flatten().and_then(|s| std::str::from_utf8(s).ok()?.parse::<u16>().ok());
        let status = status.ok_or(BadResponse::Malformed)?;
        match status {
            // We asked for no protocol change.
            101 => return Err(BadResponse::Malformed),
            100..=199 => return Ok(()),
            // Nor for a part, which could hold a part of the key.
            206 => return Err(BadResponse::Unseen),
            s => self.status = Some(s),
        }
        let mut new = l.to_vec();
        let mut length = None;
        for l in &lines[1..] {
            let colon = l.iter().position(|c| *c == b':').ok_or(BadResponse::Malformed)?;
            let (name, value) = (&l[..colon], l[colon + 1..].trim_ascii());
            // This also refuses folded lines, which could fold a key, and a space before the colon.
            if !token(name) {
                return Err(BadResponse::Malformed);
            }
            match &*name.to_ascii_lowercase() {
                b"set-cookie" | b"set-cookie2" | b"connection" | b"keep-alive" | b"upgrade" | b"alt-svc" | b"trailer" => continue,
                b"content-encoding" if !value.is_empty() && !value.eq_ignore_ascii_case(b"identity") => return Err(BadResponse::Unseen),
                b"transfer-encoding" if !value.eq_ignore_ascii_case(b"chunked") => return Err(BadResponse::Unseen),
                b"transfer-encoding" if self.chunked => return Err(BadResponse::Malformed),
                b"transfer-encoding" => self.chunked = true,
                b"content-length" => {
                    let ok = (1..=15).contains(&value.len()) && value.iter().all(u8::is_ascii_digit);
                    let n = ok.then(|| std::str::from_utf8(value).ok()?.parse::<u64>().ok()).flatten().ok_or(BadResponse::Malformed)?;
                    if length.replace(n).is_some() {
                        return Err(BadResponse::Malformed);
                    }
                }
                _ => {}
            }
            new.extend(b"\r\n");
            new.extend_from_slice(l);
        }
        if self.chunked && (length.is_some() || !lines[0].starts_with(b"HTTP/1.1")) {
            return Err(BadResponse::Malformed);
        }
        out.extend(new);
        out.extend(b"\r\nConnection: close\r\n\r\n");
        self.st = match length {
            _ if self.no_body || status == 204 || status == 304 => {
                self.chunked = false;
                Rs::Done
            }
            _ if self.chunked => Rs::ChunkSize,
            Some(0) => Rs::Done,
            Some(n) => Rs::Body(n),
            None => Rs::Rest,
        };
        Ok(())
    }
}

/// A complete response made by us.
pub fn reply(status: u16, why: &str) -> Vec<u8> {
    let reason = match status {
        400 => "Bad Request",
        403 => "Forbidden",
        417 => "Expectation Failed",
        431 => "Request Header Fields Too Large",
        _ => "Bad Gateway",
    };
    let body = format!("snowglob: {why}\n");
    format!("HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        .into_bytes()
}

/// Headers by which some servers take another method or path than the request line's.
const OVERRIDES: &[&str] = &["x-http-method-override", "x-method-override", "x-http-method", "x-original-url", "x-rewrite-url"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::tests::secret;

    fn s(more: &str) -> Arc<Secret> {
        Arc::new(secret(more).unwrap())
    }
    fn run(sec: &Arc<Secret>, input: &[u8], step: usize) -> Result<String, Deny> {
        let (mut r, mut out) = (Request::new(sec.clone()), Zeroizing::default());
        for c in input.chunks(step) {
            r.push(c, &mut out)?;
        }
        Ok(String::from_utf8(out.to_vec()).unwrap())
    }
    /// Same result however the bytes arrive.
    fn go(sec: &Arc<Secret>, input: &str) -> Result<String, Deny> {
        let a = run(sec, input.as_bytes(), usize::MAX);
        // Chunks are cut where the pieces end, so compare those by hand.
        if !input.to_ascii_lowercase().contains("chunked") {
            assert_eq!(a, run(sec, input.as_bytes(), 1), "{input:?}");
        } else {
            assert_eq!(a.is_ok(), run(sec, input.as_bytes(), 1).is_ok(), "{input:?}");
        }
        a
    }
    const TAIL: &str = "authorization: Bearer sk-0123456789\r\naccept-encoding: identity\r\nconnection: close\r\n";

    #[test]
    fn adds_the_key_and_nothing_else() {
        let out = go(&s(""), "GET /v1/models?a=b HTTP/1.1\r\nHost: API.example.com\r\nX-Other: 1\r\n\r\n").unwrap();
        assert_eq!(out, format!("GET /v1/models?a=b HTTP/1.1\r\nhost: api.example.com\r\nx-other: 1\r\n{TAIL}\r\n"));
    }
    #[test]
    fn the_guests_own_key_and_look_alikes_are_dropped() {
        let out = go(
            &s(r#","header":"x-api-key","format":"{}""#),
            "GET / HTTP/1.1\r\nHost: api.example.com\r\nX-API-Key: guest\r\nx_api_key: guest\r\nX-Api_Key: guest\r\n\r\n",
        )
        .unwrap();
        assert!(!out.contains("guest") && out.matches("sk-0123456789").count() == 1, "{out}");
    }
    #[test]
    fn hop_by_hop_headers_are_dropped() {
        let out = go(
            &s(""),
            "GET / HTTP/1.1\r\nHost: api.example.com\r\nConnection: keep-alive, Authorization, X-A, Upgrade\r\nX-A: gone\r\nUpgrade: websocket\r\nProxy-Authorization: gone\r\nTE: trailers\r\nAccept-Encoding: gzip\r\nX-B: kept\r\n\r\n",
        );
        assert_eq!(out.unwrap(), format!("GET / HTTP/1.1\r\nhost: api.example.com\r\nx-b: kept\r\n{TAIL}\r\n"));
    }
    #[test]
    fn bodies() {
        let sec = s("");
        let out = go(&sec, "POST / HTTP/1.1\r\nHost: api.example.com\r\nContent-Length: 5\r\n\r\nhelloGET /second HTTP/1.1\r\n").unwrap();
        assert!(out.ends_with("content-length: 5\r\n\r\nhello"), "{out}");
        let out = go(&sec, "POST / HTTP/1.1\r\nHost: api.example.com\r\nTransfer-Encoding: Chunked\r\n\r\n5\r\nhello\r\n00A\r\n0123456789\r\n0\r\n\r\nGET /second").unwrap();
        assert!(out.ends_with("transfer-encoding: chunked\r\n\r\n5\r\nhello\r\na\r\n0123456789\r\n0\r\n\r\n"), "{out}");
    }
    #[test]
    fn refuses_what_two_parsers_could_read_differently() {
        let sec = s("");
        let h = "Host: api.example.com\r\n";
        for r in [
            format!("GET / HTTP/1.0\r\n{h}\r\n"),
            format!("GET  / HTTP/1.1\r\n{h}\r\n"),
            format!("GET / HTTP/1.1 x\r\n{h}\r\n"),
            format!("get / HTTP/1.1\r\n{h}\r\n"),
            format!("GET /\tx HTTP/1.1\r\n{h}\r\n"),
            format!("GET /\u{e9} HTTP/1.1\r\n{h}\r\n"),
            format!("\r\nGET / HTTP/1.1\r\n{h}\r\n"),
            format!("GET / HTTP/1.1\n{h}\r\n"),
            format!("GET / HTTP/1.1\r\n{h}X: a\nY: b\r\n\r\n"),
            format!("GET / HTTP/1.1\r\n{h}X: a\rY: b\r\n\r\n"),
            format!("GET / HTTP/1.1\r\n{h}X: a\r\n folded\r\n\r\n"),
            format!("GET / HTTP/1.1\r\n{h}X : a\r\n\r\n"),
            format!("GET / HTTP/1.1\r\n{h}X\r\n\r\n"),
            format!("GET / HTTP/1.1\r\n{h}: a\r\n\r\n"),
            format!("GET / HTTP/1.1\r\n{h}X: \0\r\n\r\n"),
            format!("POST / HTTP/1.1\r\n{h}Content-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n"),
            format!("POST / HTTP/1.1\r\n{h}Content-Length: 1\r\nContent-Length: 1\r\n\r\n"),
            format!("POST / HTTP/1.1\r\n{h}Content-Length: +1\r\n\r\n"),
            format!("POST / HTTP/1.1\r\n{h}Content-Length: 1, 1\r\n\r\n"),
            format!("POST / HTTP/1.1\r\n{h}Content-Length: 9999999999999999\r\n\r\n"),
            format!("POST / HTTP/1.1\r\n{h}Transfer-Encoding: gzip, chunked\r\n\r\n"),
            format!("POST / HTTP/1.1\r\n{h}Transfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n"),
        ] {
            assert!(go(&sec, &r).is_err(), "{r:?}");
        }
        let c = format!("POST / HTTP/1.1\r\n{h}Transfer-Encoding: chunked\r\n\r\n");
        for b in [
            "5;ext\r\nhello\r\n",
            "5\nhello\r\n",
            "0x5\r\nhello\r\n",
            " 5\r\nhello\r\n",
            "\r\n",
            "123456789\r\n",
            "5\r\nhelloXX",
            "0\r\nTrailer: x\r\n\r\n",
            "aaaaaaaaaaaaaaaaaaa",
        ] {
            assert!(go(&sec, &format!("{c}{b}")).is_err(), "{b:?}");
        }
    }
    #[test]
    fn refuses_other_hosts() {
        let sec = s("");
        for r in [
            "GET / HTTP/1.1\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: api.example.com\r\nHost: evil.example\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: api.example.com:8080\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: api.example.com@evil.example\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: \r\n\r\n",
            "GET https://evil.example/ HTTP/1.1\r\nHost: api.example.com\r\n\r\n",
            "GET evil.example/ HTTP/1.1\r\nHost: api.example.com\r\n\r\n",
            "OPTIONS * HTTP/1.1\r\nHost: api.example.com\r\n\r\n",
        ] {
            assert!(go(&sec, r).is_err(), "{r:?}");
        }
    }
    #[test]
    fn methods_paths_and_sizes() {
        let sec = s(r#","methods":["POST"],"paths":["/v1/chat"]"#);
        let r = |m: &str, p: &str| go(&sec, &format!("{m} {p} HTTP/1.1\r\nHost: api.example.com\r\n\r\n"));
        assert!(r("POST", "/v1/chat?x").is_ok());
        for (m, p) in
            [("GET", "/v1/chat"), ("POST", "/v1/keys"), ("POST", "/v1/chat/../keys"), ("TRACE", "/v1/chat"), ("CONNECT", "/v1/chat")]
        {
            assert_eq!(r(m, p).unwrap_err().0, 403, "{m} {p}");
        }
        // Headers by which some servers take another method or path than the request line's.
        for h in [
            "X-HTTP-Method-Override: DELETE",
            "X-Method-Override: DELETE",
            "X-HTTP-Method: DELETE",
            "X-Original-URL: /v1/keys",
            "X-Rewrite-URL: /v1/keys",
            // Servers that make variables of headers (CGI, Rack, PHP) read `_` as `-`.
            "X_HTTP_Method_Override: DELETE",
            "X_Original_URL: /v1/keys",
        ] {
            let q = format!("POST /v1/chat HTTP/1.1\r\nHost: api.example.com\r\n{h}\r\n\r\n");
            assert_eq!(go(&sec, &q).unwrap_err().0, 403, "{h}");
            assert!(go(&s(""), &q).is_ok(), "{h} without rules");
        }
        let long = format!("GET / HTTP/1.1\r\nHost: api.example.com\r\nX: {}", "a".repeat(HEAD_MAX));
        assert_eq!(run(&s(""), long.as_bytes(), 4096), Err(Deny(431, "request head too large")));
        let many = format!("GET / HTTP/1.1\r\nHost: api.example.com\r\n{}\r\n", "a: b\r\n".repeat(101));
        assert_eq!(go(&s(""), &many).unwrap_err().0, 431);
    }

    fn resp(sec: &Arc<Secret>, input: &[u8], step: usize) -> Result<String, BadResponse> {
        let (mut r, mut out) = (Response::new(sec.clone()), Vec::new());
        for c in input.chunks(step) {
            r.push(c, &mut out)?;
        }
        r.finish(&mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }
    #[test]
    fn responses_lose_cookies_and_interim_heads() {
        let r = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nSet-Cookie: session=1\r\nX: y\r\nConnection: keep-alive\r\n\r\nbody sk-01234 body";
        for step in [1, 5, 999] {
            assert_eq!(resp(&s(""), r, step).unwrap(), "HTTP/1.1 200 OK\r\nX: y\r\nConnection: close\r\n\r\nbody sk-01234 body");
        }
    }
    #[test]
    fn a_repeated_key_never_gets_through() {
        let b = s(r#","basic":"me""#);
        // Its base64 has a `+`, which URL-safe base64 writes as `-`.
        let u = s(r#","basic":"x~~""#);
        let sent = b.value.strip_prefix("Basic ").unwrap().to_string();
        for (sec, leak) in [
            (s(""), "sk-0123456789".to_string()),
            (b.clone(), sent.clone()),
            (b.clone(), sent.replace('=', "%3D")),
            (u.clone(), u.value.strip_prefix("Basic ").unwrap().replace('+', "-").replace('/', "_")),
            (b, "sk-0123456789".into()),
        ] {
            for text in
                [format!("HTTP/1.1 200 OK\r\n\r\nyou sent sk-012 {leak} thanks"), format!("HTTP/1.1 200 OK\r\nX-Echo: {leak}\r\n\r\n")]
            {
                for step in 1..40 {
                    let (mut r, mut out) = (Response::new(sec.clone()), Vec::new());
                    let res = text.as_bytes().chunks(step).try_for_each(|c| r.push(c, &mut out));
                    assert_eq!(res, Err(BadResponse::Leak));
                    assert!(!String::from_utf8_lossy(&out).contains(&leak[..leak.len() - 1]), "step {step}");
                }
            }
        }
    }
    /// What a client makes of a response: the body without its framing.
    fn body(r: &str) -> String {
        let (head, mut b) = r.split_once("\r\n\r\n").unwrap();
        if !head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
            return b.into();
        }
        let mut all = String::new();
        loop {
            let (n, rest) = b.split_once("\r\n").unwrap();
            let n = usize::from_str_radix(n, 16).unwrap();
            if n == 0 {
                assert_eq!(rest, "\r\n");
                return all;
            }
            all += &rest[..n];
            b = rest[n..].strip_prefix("\r\n").unwrap();
        }
    }
    fn chunked(pieces: &[&str]) -> String {
        let l: String = pieces.iter().map(|p| format!("{:x};ext=1\r\n{p}\r\n", p.len())).collect();
        format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: X-T\r\n\r\n{l}0\r\nX-T: 1\r\n\r\n")
    }
    /// The client puts the chunks together, so what lies between them hides nothing.
    #[test]
    fn a_key_in_two_chunks_is_a_key() {
        for cut in 1..13 {
            let (a, b) = "sk-0123456789".split_at(cut);
            for step in 1..30 {
                assert_eq!(resp(&s(""), chunked(&["you sent ", a, b, "."]).as_bytes(), step), Err(BadResponse::Leak), "{cut} {step}");
            }
        }
        for step in [1, 7, 999] {
            let r = resp(&s(""), chunked(&["one sk-01", "234, ", "two"]).as_bytes(), step).unwrap();
            assert_eq!(body(&r), "one sk-01234, two");
            assert!(!r.contains("X-T") && !r.contains("ext"), "{r}");
        }
    }
    /// How a server writes a key that somebody sent it depends on what it writes it into.
    #[test]
    fn a_key_is_found_however_its_characters_are_written() {
        let j = r#"{"name":"k","host":"api.example.com","file":"/x"}"#;
        let sec = Arc::new(Secret::new(serde_json::from_str(j).unwrap(), "sk/ab+c=\"d&e%41").unwrap());
        for form in [
            "sk/ab+c=\"d&e%41",
            "sk%2Fab%2Bc%3D%22d%26e%2541",
            "sk%2fab%2bc%3d%22d%26e%2541",
            "%73k%2Fab+c=%22d%26e%2541",
            r#"sk\/ab+c=\"d&e%41"#,
            r#"sk\u002fab\u002Bc\u003d\u0022d\u0026e%41"#,
            r#"\x73k/ab+c=\"d&e%41"#,
            "sk/ab&#43;c=&#34;d&amp;e%41",
            "sk&#x2F;ab&#x2b;c&#61;&quot;d&amp;e%41",
        ] {
            for step in [1, 2, 3, 5, 999] {
                for r in [format!("HTTP/1.1 200 OK\r\n\r\n<p>{form}</p>"), format!("HTTP/1.1 302 Found\r\nLocation: /?{form}\r\n\r\n")] {
                    assert_eq!(resp(&sec, r.as_bytes(), step), Err(BadResponse::Leak), "{form} {step}");
                }
            }
        }
        // And nothing else is touched or kept back at the end.
        for text in ["100% sure", "a\\", "sk/ab+c=\"d&e%4", "%", "&", "&#", "\\u00", "sk%2", "%%%2F&&#x2F\\\\"] {
            for step in [1, 2, 999] {
                let r = resp(&sec, format!("HTTP/1.1 200 OK\r\n\r\n{text}").as_bytes(), step).unwrap();
                assert_eq!(body(&r), text);
            }
        }
    }
    #[test]
    fn what_cannot_be_searched_does_not_pass() {
        for h in [
            "Content-Encoding: gzip",
            "content-encoding: identity, br",
            "Content-Encoding:\r\n x-gzip",
            "Transfer-Encoding: gzip, chunked",
            "Transfer-Encoding: gzip",
            "Transfer-Encoding: chunked\r\nTransfer-Encoding: gzip",
            "Transfer-Encoding: chunked\r\nContent-Length: 3",
            "Transfer-Encoding : chunked",
            "Content-Length: 3\r\nContent-Length: 4",
            "Content-Length: 3, 3",
            "X: sk-01\r\n 23456789",
        ] {
            let r = resp(&s(""), format!("HTTP/1.1 200 OK\r\n{h}\r\n\r\nabc").as_bytes(), 999);
            assert!(r.is_err(), "{h}: {r:?}");
        }
        // A part holds a part of the key.
        assert!(resp(&s(""), b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/9\r\n\r\nabc", 999).is_err());
        let r = go(&s(""), "GET / HTTP/1.1\r\nHost: api.example.com\r\nRange: bytes=0-2\r\nIf-Range: x\r\n\r\n").unwrap();
        assert!(!r.to_ascii_lowercase().contains("range"), "{r}");
        assert!(resp(&s(""), b"HTTP/1.1 200 OK\r\nContent-Encoding: identity\r\n\r\nabc", 999).is_ok());
    }
    #[test]
    fn a_body_ends_where_it_says() {
        for (r, want) in [
            ("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcHTTP/1.1 200 OK\r\n\r\nsmuggled", Some("abc")),
            ("HTTP/1.1 204 No Content\r\n\r\nsmuggled", Some("")),
            ("HTTP/1.1 304 Not Modified\r\nContent-Length: 9\r\n\r\n", Some("")),
            ("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabc", None),
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n", None),
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nabc\r\n0\r\n\r\n", None),
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabcd\r\n0\r\n\r\n", None),
        ] {
            for step in [1, 4, 999] {
                assert_eq!(resp(&s(""), r.as_bytes(), step).ok().map(|r| body(&r)).as_deref(), want, "{r}");
            }
        }
    }
    #[test]
    fn streams_are_not_held_back() {
        let (mut r, mut out) = (Response::new(s("")), Vec::new());
        r.push(b"HTTP/1.1 200 OK\r\n\r\ndata: 1\n\n", &mut out).unwrap();
        assert!(out.ends_with(b"data: 1\n\n"));
    }
    #[test]
    fn odd_responses() {
        for r in [
            &b"HTTP/1.1 101 Switching\r\n\r\n"[..],
            b"SSH-2.0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n",
            b"",
            b"HTTP/1.1 200 OK\nX: y\r\n\r\n",
            b"HTTP/1.1 abc\r\n\r\n",
        ] {
            assert_eq!(resp(&s(""), r, 999), Err(BadResponse::Malformed), "{r:?}");
        }
    }
}
