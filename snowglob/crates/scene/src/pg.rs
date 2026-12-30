//! A small Postgres client on a connection that the host injects into the machine.
use snowglob_crystal::ConnId;

use crate::recipe::Db;
use crate::sql;
use crate::vm::{Halt, Vm};

/// What the server says about a statement it refused.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerError {
    pub code: String,
    pub message: String,
    pub detail: Vec<(&'static str, String)>,
    /// Character of the statement, counted from 1.
    pub position: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum PgError {
    Server(ServerError),
    Halt(Halt),
    Other(String),
}
impl From<Halt> for PgError {
    fn from(h: Halt) -> PgError {
        PgError::Halt(h)
    }
}
impl std::fmt::Display for PgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PgError::Server(e) => {
                write!(f, "{} (SQLSTATE {})", e.message, e.code)?;
                e.detail.iter().try_for_each(|(k, v)| write!(f, "\n{k}: {v}"))
            }
            PgError::Halt(h) => h.fmt(f),
            PgError::Other(s) => f.write_str(s),
        }
    }
}

pub struct Pg {
    conn: ConnId,
    /// Warnings and notices since the last look.
    pub notices: Vec<String>,
    /// Process id and secret that allow to cancel this session's queries.
    pub cancel: Vec<u8>,
}
/// A row of text values; `None` is NULL.
pub type Row = Vec<Option<String>>;

fn fields(b: &[u8]) -> ServerError {
    let mut e = ServerError::default();
    for f in b.split(|b| *b == 0).filter(|f| !f.is_empty()) {
        let v = String::from_utf8_lossy(&f[1..]).into_owned();
        match f[0] {
            b'C' => e.code = v,
            b'M' => e.message = v,
            b'P' => e.position = v.parse().ok(),
            b'D' => e.detail.push(("detail", v)),
            b'H' => e.detail.push(("hint", v)),
            b'q' => e.detail.push(("in", v)),
            b'W' => e.detail.push(("where", v)),
            _ => {}
        }
    }
    e
}
fn row(b: &[u8]) -> Option<Row> {
    let mut b = b.get(2..)?;
    let mut r = Vec::new();
    while b.len() >= 4 {
        let n = i32::from_be_bytes(b[..4].try_into().ok()?);
        b = &b[4..];
        r.push(match usize::try_from(n) {
            Ok(n) => {
                let v = b.get(..n)?;
                b = &b[n..];
                Some(String::from_utf8_lossy(v).into_owned())
            }
            Err(_) => None,
        });
    }
    Some(r)
}

impl Pg {
    /// Connect as if from 127.0.0.1, waiting while the server is not up yet.
    pub fn connect(vm: &mut Vm, db: &Db) -> Result<Pg, PgError> {
        loop {
            match vm.m.connect(db.port, ([127, 0, 0, 1], 50000).into()) {
                Ok(conn) => {
                    let mut pg = Pg { conn, notices: vec![], cancel: vec![] };
                    match pg.startup(vm, db) {
                        // Starting up, shutting down, or recovering.
                        Err(PgError::Server(e)) if matches!(&*e.code, "57P03" | "57P01" | "57P02") => pg.close(vm)?,
                        Err(e) => return Err(e),
                        Ok(()) => return Ok(pg),
                    }
                }
                Err(snowglob_crystal::Errno::ECONNREFUSED | snowglob_crystal::Errno::EAGAIN) => {}
                Err(e) => return Err(PgError::Other(format!("cannot connect to port {}: {e}", db.port))),
            }
            vm.sleep(20_000_000)?;
        }
    }
    fn startup(&mut self, vm: &mut Vm, db: &Db) -> Result<(), PgError> {
        let mut b = vec![0, 3, 0, 0];
        for s in ["user", &db.user, "database", &db.database, "application_name", "snowglob-template", "client_encoding", "UTF8", ""] {
            b.extend_from_slice(s.as_bytes());
            b.push(0);
        }
        self.send(vm, None, &b)?;
        loop {
            let (t, b) = self.message(vm)?;
            match t {
                b'R' => match b.get(..4).map(|b| b[3]) {
                    Some(0) => {}
                    Some(3) => {
                        let p = db
                            .password
                            .as_ref()
                            .ok_or_else(|| PgError::Other("the server wants a password; set it under [postgres]".into()))?;
                        self.send(vm, Some(b'p'), &[p.as_bytes(), b"\0"].concat())?;
                    }
                    _ => {
                        let m = "the server wants an encrypted password, which the builder cannot send: \
                                 allow 127.0.0.1 with `trust` in pg_hba.conf, as the official image does, or use `run` with psql";
                        return Err(PgError::Other(m.into()));
                    }
                },
                b'E' => return Err(PgError::Server(fields(&b))),
                b'K' => self.cancel = b,
                b'Z' => return Ok(()),
                _ => {}
            }
        }
    }
    fn send(&self, vm: &mut Vm, tag: Option<u8>, body: &[u8]) -> Result<(), PgError> {
        let len = u32::try_from(body.len() + 4).map_err(|_| PgError::Other("a statement is longer than 4 GiB".into()))?;
        let mut b = Vec::with_capacity(body.len() + 5);
        b.extend(tag);
        b.extend_from_slice(&len.to_be_bytes());
        b.extend_from_slice(body);
        let mut at = 0;
        while at < b.len() {
            let n = vm.m.conn_send(self.conn, &b[at..]);
            at += n;
            if n == 0 {
                if vm.conns.get(&self.conn).is_some_and(|c| c.closed) {
                    return Err(PgError::Other("the server closed the connection".into()));
                }
                vm.sleep(100_000)?;
            }
        }
        Ok(())
    }
    /// The next message that is not about something else.
    fn message(&mut self, vm: &mut Vm) -> Result<(u8, Vec<u8>), PgError> {
        let conn = self.conn;
        loop {
            let m = vm.until(|vm| {
                let c = vm.conns.entry(conn).or_default();
                let n = c.data.get(1..5).map(|b| u32::from_be_bytes(b.try_into().expect("four bytes")) as usize + 1);
                match n {
                    Some(n) if n >= 5 && c.data.len() >= n => Some(Some(c.data.drain(..n).collect::<Vec<u8>>())),
                    _ => c.closed.then_some(None),
                }
            })?;
            let Some(m) = m else { return Err(PgError::Other("the server closed the connection".into())) };
            if m[0] == b'N' {
                self.notices.push(fields(&m[5..]).message);
                continue;
            }
            return Ok((m[0], m[5..].to_vec()));
        }
    }
    /// Run one statement; `copy` is what a `COPY FROM STDIN` reads.
    pub fn query(&mut self, vm: &mut Vm, text: &str, copy: Option<&str>) -> Result<Vec<Row>, PgError> {
        if text.contains('\0') {
            return Err(PgError::Other("SQL cannot contain NUL".into()));
        }
        self.send(vm, Some(b'Q'), &[text.as_bytes(), b"\0"].concat())?;
        let (mut rows, mut failed) = (Vec::new(), None);
        loop {
            let (t, b) = self.message(vm)?;
            match t {
                b'D' => rows.push(row(&b).ok_or_else(|| PgError::Other("malformed answer from the server".into()))?),
                b'E' => failed = failed.or(Some(fields(&b))),
                b'G' => match copy {
                    Some(d) => {
                        for c in d.as_bytes().chunks(32 << 10) {
                            self.send(vm, Some(b'd'), c)?;
                        }
                        self.send(vm, Some(b'c'), &[])?;
                    }
                    None => self.send(vm, Some(b'f'), b"no data given\0")?,
                },
                b'Z' => return failed.map_or(Ok(rows), |e| Err(PgError::Server(e))),
                _ => {}
            }
        }
    }
    /// Run all statements of `text`. An error comes with the line it is on.
    pub fn script(&mut self, vm: &mut Vm, text: &str) -> Result<Vec<Row>, (usize, PgError)> {
        let l = sql::split(text)
            .map_err(|(line, s)| (line, PgError::Other(format!("{s:?} is a psql command, not SQL; use `run` with psql"))))?;
        let mut last = Vec::new();
        for s in l {
            last = self.query(vm, s.text, s.copy).map_err(|e| {
                let at = match &e {
                    PgError::Server(ServerError { position: Some(p), .. }) => s.text.chars().take(p - 1).filter(|c| *c == '\n').count(),
                    _ => 0,
                };
                (s.line + at, e)
            })?;
        }
        Ok(last)
    }
    /// Say goodbye and wait until the server has let go of the connection.
    pub fn close(self, vm: &mut Vm) -> Result<(), PgError> {
        // Fails only if the server was faster.
        let _ = self.send(vm, Some(b'X'), &[]);
        let conn = self.conn;
        vm.until(|vm| vm.conns.get(&conn).is_some_and(|c| c.closed).then_some(()))?;
        vm.m.conn_close(conn);
        vm.conns.remove(&conn);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The database in the machine is a guest: what it sends may be anything.
    #[test]
    fn damaged_rows_are_refused_or_read_inside() {
        let mut r = crate::noise::Noise::new();
        let good = [&[0, 3, 0, 0, 0, 2][..], b"ab", &[0xff; 4], &[0, 0, 0, 0]].concat();
        assert_eq!(row(&good), Some(vec![Some("ab".into()), None, Some("".into())]));
        for _ in 0..crate::noise::rounds(50_000) {
            let b = r.damage(&good, &[&[0x7f, 0xff, 0xff, 0xff], &[0, 0, 0, 1]]);
            let long = row(&b).map_or(0, |v| v.iter().flatten().filter(|s| !s.contains('\u{fffd}')).map(String::len).sum());
            assert!(long <= b.len());
            let _ = fields(&b);
        }
    }
}
