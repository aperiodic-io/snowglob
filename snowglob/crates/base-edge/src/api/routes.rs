//! Which route a request takes, from its method and the decoded parts of its path. Every route of the API is one variant here,
//! and every other path has its own answer: there is no route that a handler could reach by a path not listed.
use super::{fail, Fail};

#[derive(Debug, PartialEq, Eq)]
pub enum Route<'a> {
    /// `/healthz`
    Health,
    /// `/v1/...`
    V1(V1<'a>),
    /// `/api/console/...`
    Console(Console<'a>),
    /// Any other `/api/...`
    NoEndpoint,
    /// Pages and files of the console.
    Asset,
}
/// The data plane. `&str` are path parts as sent, decoded; a session's name is looked up as it is, so that one that can't exist is
/// a 404 like one that doesn't.
#[derive(Debug, PartialEq, Eq)]
pub enum V1<'a> {
    List,
    Create,
    Get(&'a str),
    Delete(&'a str),
    Exec(&'a str),
    Rpc(&'a str),
    Stream(&'a str),
    Fork(&'a str),
    GetFile(&'a str),
    PutFile(&'a str),
    Branch(&'a str),
    Checkout(&'a str),
    Undo(&'a str),
    Interrupt(&'a str),
    Park(&'a str),
    Services(&'a str),
    SetService(&'a str, &'a str),
    StopService(&'a str, &'a str),
    Status(&'a str),
    Disk,
    Templates(Templates<'a>),
    /// Under `/sessions`, but no operation: 405 for a known depth, 404 beyond.
    NoOperation(u16),
    NoEndpoint,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Templates<'a> {
    List,
    Get(&'a str),
    /// The built-in template.
    DeleteDefault,
    Delete(&'a str),
    Build,
    NotAllowed,
}
/// The console's own endpoints; those before `Keys` need no key.
#[derive(Debug, PartialEq, Eq)]
pub enum Console<'a> {
    Login,
    Logout,
    Me,
    DemoToken,
    Comparison,
    Keys,
    MakeKey,
    RevokeKey(&'a str),
    Usage,
    Stats,
    Sessions,
    DeleteSession(&'a str),
    Templates(Templates<'a>),
    Playground,
    Burst,
    NoEndpoint,
}
impl Console<'_> {
    /// Open to everybody: what comes before signing in.
    pub fn open(&self) -> bool {
        matches!(self, Console::Login | Console::Logout | Console::Me | Console::DemoToken | Console::Comparison)
    }
}

pub fn route<'a>(method: &'a str, s: &[&'a str]) -> Route<'a> {
    match s {
        ["healthz"] => Route::Health,
        ["v1", rest @ ..] => Route::V1(v1(method, rest)),
        ["api", "console", rest @ ..] => Route::Console(console(method, rest)),
        ["api", ..] => Route::NoEndpoint,
        _ => Route::Asset,
    }
}
/// Behind the front, these are open to whoever reaches the tenant `local` without a key.
pub fn open_at_home(s: &[&str]) -> bool {
    matches!(s, ["healthz"] | ["api", "console", "demo-token" | "comparison"])
}

pub fn v1<'a>(m: &str, s: &[&'a str]) -> V1<'a> {
    match (m, s) {
        ("GET", ["sessions"]) => V1::List,
        ("POST", ["sessions"]) => V1::Create,
        ("GET", ["sessions", n]) => V1::Get(n),
        ("DELETE", ["sessions", n]) => V1::Delete(n),
        ("POST", ["sessions", n, "exec"]) => V1::Exec(n),
        ("POST", ["sessions", n, "rpc"]) => V1::Rpc(n),
        ("POST", ["sessions", n, "exec", "stream"]) => V1::Stream(n),
        ("POST", ["sessions", n, "fork"]) => V1::Fork(n),
        ("GET", ["sessions", n, "files"]) => V1::GetFile(n),
        ("PUT", ["sessions", n, "files"]) => V1::PutFile(n),
        ("POST", ["sessions", n, "branch"]) => V1::Branch(n),
        ("POST", ["sessions", n, "checkout"]) => V1::Checkout(n),
        ("POST", ["sessions", n, "undo"]) => V1::Undo(n),
        ("POST", ["sessions", n, "interrupt"]) => V1::Interrupt(n),
        ("POST", ["sessions", n, "park"]) => V1::Park(n),
        ("GET", ["sessions", n, "services"]) => V1::Services(n),
        ("PUT", ["sessions", n, "services", port]) => V1::SetService(n, port),
        ("DELETE", ["sessions", n, "services", port]) => V1::StopService(n, port),
        ("GET", ["sessions", n, "status"]) => V1::Status(n),
        ("GET", ["disk"]) => V1::Disk,
        (_, ["templates", rest @ ..]) => V1::Templates(templates(m, rest)),
        (_, ["sessions", ..]) => V1::NoOperation(if s.len() <= 4 { 405 } else { 404 }),
        _ => V1::NoEndpoint,
    }
}
pub fn templates<'a>(m: &str, s: &[&'a str]) -> Templates<'a> {
    match (m, s) {
        ("GET", []) => Templates::List,
        ("GET", [n]) => Templates::Get(n),
        ("DELETE", ["default"]) => Templates::DeleteDefault,
        ("DELETE", [n]) => Templates::Delete(n),
        ("POST", []) => Templates::Build,
        _ => Templates::NotAllowed,
    }
}
pub fn console<'a>(m: &str, s: &[&'a str]) -> Console<'a> {
    match (m, s) {
        ("POST", ["login"]) => Console::Login,
        ("POST", ["logout"]) => Console::Logout,
        ("GET", ["me"]) => Console::Me,
        ("GET", ["demo-token"]) => Console::DemoToken,
        ("GET", ["comparison"]) => Console::Comparison,
        ("GET", ["keys"]) => Console::Keys,
        ("POST", ["keys"]) => Console::MakeKey,
        ("DELETE", ["keys", id]) => Console::RevokeKey(id),
        ("GET", ["usage"]) => Console::Usage,
        ("GET", ["stats"]) => Console::Stats,
        ("GET", ["sessions"]) => Console::Sessions,
        ("DELETE", ["sessions", n]) => Console::DeleteSession(n),
        (_, ["templates", rest @ ..]) => Console::Templates(templates(m, rest)),
        ("POST", ["playground"]) => Console::Playground,
        ("POST", ["burst"]) => Console::Burst,
        _ => Console::NoEndpoint,
    }
}

pub const NOT_YOURS: &str = "demo tokens only reach their own demo- sessions";
/// What a demo token may ask for: a few operations, and only on sessions whose name begins with `demo-`.
pub fn demo_may(m: &str, s: &[&str]) -> Result<(), Fail> {
    let allowed = matches!(
        (m, s),
        ("POST", ["sessions"] | ["sessions", _, "exec" | "rpc" | "branch" | "checkout" | "undo"] | ["sessions", _, "exec", "stream"])
            | ("GET", ["sessions", _, "files"])
    );
    if !allowed {
        return fail(403, "demo tokens cannot do this");
    }
    if let ["sessions", name, ..] = s {
        if !name.starts_with("demo-") {
            return fail(403, NOT_YOURS);
        }
    }
    Ok(())
}
