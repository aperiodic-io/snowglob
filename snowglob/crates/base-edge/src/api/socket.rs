//! The Unix socket: one JSON object per line, each an operation on the connection's own session.
use super::exec::Call;
use super::services::which;
use super::{fail, only, strict, Fail};
use crate::json::J;

/// What a line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Exec(Call),
    Interrupt,
    Services,
    Status,
    Branch(String),
    Checkout(String, bool),
    Undo(bool),
    /// The port as it was given, and which it is (None: all).
    StopService(String, Option<u16>),
}
/// One line: the client's `id`, given back as it is, whether it is an interrupt (which may overtake others even if it is wrong),
/// and the operation or why there is none. The fields are private: only `line` builds one, so the operation has been checked at
/// the door.
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::socket::Line;
/// fn f(l: Line) -> snowglob_base_edge::json::J {
///     l.id
/// }
/// ```
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::socket::Line;
/// fn f(mut l: Line) { l.interrupt = true; }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    id: J,
    interrupt: bool,
    op: Result<Op, Fail>,
}
/// None: the line is no JSON.
pub fn line(b: &[u8]) -> Option<Line> {
    let q = J::parse(b.trim_ascii()).ok()?;
    Some(Line { id: q.get("id").clone(), interrupt: q.get("op").str() == Some("interrupt"), op: op(&q) })
}
impl Line {
    /// The client's `id`, given back as it is.
    pub fn id(&self) -> &J {
        &self.id
    }
    /// Whether this is an interrupt, which may overtake others even if it is wrong.
    pub fn interrupt(&self) -> bool {
        self.interrupt
    }
    /// The operation, or why there is none.
    pub fn op(&self) -> &Result<Op, Fail> {
        &self.op
    }
    /// The `id` and the operation, taken out.
    pub fn into_parts(self) -> (J, Result<Op, Fail>) {
        (self.id, self.op)
    }
}
fn op(q: &J) -> Result<Op, Fail> {
    let name = || q.get("name").str().filter(|s| !s.is_empty()).map(String::from).ok_or((400, "'name' is required".to_string()));
    let op = q.get("op").str().unwrap_or("");
    let known: &[&str] = match op {
        "exec" => &["id", "op", "command", "timeout_ms", "env"],
        "branch" => &["id", "op", "name"],
        "checkout" => &["id", "op", "name", "fresh"],
        "undo" => &["id", "op", "fresh"],
        "stop_service" => &["id", "op", "port"],
        _ => &["id", "op"],
    };
    only(q, "", known)?;
    Ok(match op {
        "exec" => Op::Exec(Call::of(q, false, false)?),
        "interrupt" => Op::Interrupt,
        "services" => Op::Services,
        "status" => Op::Status,
        "branch" => Op::Branch(name()?),
        "checkout" => Op::Checkout(name()?, strict(q)?),
        "undo" => Op::Undo(strict(q)?),
        "stop_service" => {
            let p = q.get("port").str().map(String::from).or(q.get("port").u64().map(|p| p.to_string())).unwrap_or_default();
            let port = which(&p)?;
            Op::StopService(p, port)
        }
        o => return fail(400, format!("unknown op '{o}'")),
    })
}
