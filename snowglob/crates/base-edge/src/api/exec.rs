//! `POST /v1/sessions/NAME/exec`, `.../rpc` and `.../exec/stream`: one command, and where it runs.
use std::time::Duration;

use super::sessions::{Create, Env, TemplateWish};
use super::{body, fail, Fail};
use crate::json::J;

pub const EXEC: &[&str] = &["command", "timeout_ms", "env", "template", "ephemeral", "create_if_missing"];
/// Clients send `hot_grace_ms`, how long to keep the interpreter loaded. Here it always stays.
pub const RPC: &[&str] = &["code", "payload", "timeout_ms", "env", "template", "ephemeral", "create_if_missing", "hot_grace_ms"];
const DEFAULT_TIMEOUT_MS: u64 = 30_000;
const MAX_TIMEOUT_MS: u64 = 3_600_000;
/// What a demo token's command may take at most.
const DEMO_TIMEOUT_MS: u64 = 5_000;

/// What runs: a shell command (not empty, no NUL), or Python code or a payload for the session's interpreter, exactly one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Exec { cmd: String, env: Env },
    Rpc { code: Option<String>, payload: Option<String>, env: Env },
}
/// One command, and how long it may take: more than 0, at most an hour, or 5 s with a demo token. The fields are private: only
/// `of` builds one, so the command and the timeout have been checked at the door.
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::exec::{Call, Command};
/// # use snowglob_base_edge::api::sessions::Env;
/// # use std::time::Duration;
/// let c = Call { command: Command::Exec { cmd: "ls".into(), env: Env::default() }, timeout: Duration::from_secs(0) };
/// ```
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::exec::Call;
/// # use std::time::Duration;
/// fn f(mut c: Call) { c.timeout = Duration::from_secs(0); }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    command: Command,
    timeout: Duration,
}
impl Call {
    /// The command of a body: `rpc` for `.../rpc`, `demo` with a demo token.
    pub fn of(b: &J, rpc: bool, demo: bool) -> Result<Call, Fail> {
        let env = Env::of(b)?;
        let max = if demo { DEMO_TIMEOUT_MS } else { MAX_TIMEOUT_MS };
        let ms = match b.get("timeout_ms") {
            J::Null => DEFAULT_TIMEOUT_MS,
            v => v.u64().filter(|v| *v > 0).ok_or((400, "'timeout_ms' must be a positive integer".to_string()))?,
        };
        let text = |k: &str| match b.get(k) {
            J::Null => Ok(None),
            J::Str(s) => Ok(Some(s.clone())),
            _ => fail(400, format!("'{k}' must be a string")),
        };
        let command = if rpc {
            if b.get("hot_grace_ms") != &J::Null && b.get("hot_grace_ms").u64().is_none() {
                return fail(400, "'hot_grace_ms' must be a whole number");
            }
            let (code, payload) = (text("code")?, text("payload")?);
            if code.is_some() == payload.is_some() {
                return fail(400, "exactly one of 'code' and 'payload' is required");
            }
            Command::Rpc { code, payload, env }
        } else {
            let cmd = text("command")?.filter(|c| !c.is_empty() && !c.contains('\0'));
            Command::Exec { cmd: cmd.ok_or((400, "'command' is required".to_string()))?, env }
        };
        Ok(Call { command, timeout: Duration::from_millis(ms.min(max)) })
    }
    /// The command, as checked at the door.
    pub fn command(&self) -> &Command {
        &self.command
    }
    /// How long the command may take.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }
    /// The command, taken out.
    pub fn into_command(self) -> Command {
        self.command
    }
}

/// Where a command runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A machine of the template for this command only.
    Ephemeral(TemplateWish),
    /// The session of the name; if there is none, one made as this says, or why none can be made of it. The name and the template
    /// are only checked where one is made: a session that is there is used whatever they are.
    OrMake(Result<Create, Fail>),
    /// The session of the name, which must be there.
    Named,
}
/// A command and where it runs. The fields are private: only `parse` builds one, so the command and the target have been checked
/// at the door.
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::exec::Exec;
/// fn f(e: Exec) -> snowglob_base_edge::api::exec::Call {
///     e.call
/// }
/// ```
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::exec::Exec;
/// fn f(mut e: Exec, c: snowglob_base_edge::api::exec::Call) { e.call = c; }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exec {
    call: Call,
    target: Result<Target, Fail>,
}
impl Exec {
    /// The body of `.../exec` (`rpc` false), `.../rpc` or `.../exec/stream` for the session `name`.
    pub fn parse(b: &[u8], name: &str, rpc: bool, demo: bool) -> Result<Exec, Fail> {
        let b = body(b, if rpc { RPC } else { EXEC })?;
        let call = Call::of(&b, rpc, demo)?;
        Ok(Exec { call, target: Exec::where_of(&b, name, demo) })
    }
    /// `template` is read only where a machine is made, so a wrong one is refused only there, as it always was.
    fn where_of(b: &J, name: &str, demo: bool) -> Result<Target, Fail> {
        if b.get("ephemeral").bool() {
            return TemplateWish::of(b, demo).map(Target::Ephemeral);
        }
        if b.get("create_if_missing").bool() {
            return Ok(Target::OrMake(Create::missing(name, b, demo)));
        }
        Ok(Target::Named)
    }
    /// Where it runs, or why that can't be said. The server asks after it has checked what comes before.
    pub fn target(&self) -> Result<&Target, Fail> {
        self.target.as_ref().map_err(Clone::clone)
    }
    /// The command and its timeout, as checked at the door.
    pub fn call(&self) -> &Call {
        &self.call
    }
    /// The command and its timeout, taken out.
    pub fn into_call(self) -> Call {
        self.call
    }
}
