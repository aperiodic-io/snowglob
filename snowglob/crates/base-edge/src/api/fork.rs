//! `POST /v1/sessions/NAME/fork`: copies of a session.
use super::sessions::{LimitAsk, NetworkWish};
use super::{body, fail, strict, text, Fail, Name};
use crate::json::J;

pub const FORK: &[&str] = &["session_id", "branch", "exact", "fresh", "count", "expires_after_s", "limits", "network"];

/// What a fork asks for. The fields are private: only `parse` builds one, so every value has been checked at the door.
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::fork::Fork;
/// # use snowglob_base_edge::api::sessions::LimitAsk;
/// let f = Fork {
///     name: None,
///     branch: None,
///     exact: false,
///     strict: false,
///     count: None,
///     limits: LimitAsk::default(),
///     network: None,
/// };
/// ```
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::fork::Fork;
/// fn f(mut fork: Fork) { fork.exact = true; }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fork {
    name: Option<String>,
    branch: Option<String>,
    /// The copy repeats everything, random numbers and secrets included.
    exact: bool,
    /// Refused if a program in it is known to repeat its random numbers. Never with `exact`.
    strict: bool,
    /// So many copies, 1 to 256, named NAME-1 and on; none: one, named NAME.
    count: Option<u64>,
    limits: LimitAsk,
    network: Option<NetworkWish>,
}
impl Fork {
    pub fn parse(b: &[u8]) -> Result<Fork, Fail> {
        let b = body(b, FORK)?;
        let (name, branch) = (text(&b, "session_id")?, text(&b, "branch")?);
        let exact = match b.get("exact") {
            J::Null => false,
            J::Bool(v) => *v,
            _ => return fail(400, "'exact' must be true or false"),
        };
        let strict = strict(&b)?;
        if exact && strict {
            return fail(400, "'exact' repeats everything, so 'fresh' cannot be \"strict\"");
        }
        let count = match b.get("count") {
            J::Null => None,
            v => Some(v.u64().filter(|n| (1..=256).contains(n)).ok_or((400, "'count' must be 1 to 256".to_string()))?),
        };
        Ok(Fork { name, branch, exact, strict, count, limits: LimitAsk::of(&b)?, network: NetworkWish::of(&b)? })
    }
    /// The names of the copies, with `random` the name of the first if the client gave none. Asked by the server after it has
    /// checked the network, which comes first.
    pub fn names(&self, random: impl FnOnce() -> String) -> Result<Vec<Name>, Fail> {
        let base = self.name.clone().unwrap_or_else(random);
        let names: Vec<String> = match self.count {
            None => vec![base],
            Some(n) => (1..=n).map(|i| format!("{base}-{i}")).collect(),
        };
        names
            .iter()
            .map(|n| Name::new(n).ok_or((400, format!("'{n}' is not a valid name: use 1-64 letters, digits, '-', '_' or '.'"))))
            .collect()
    }
    /// The branch to copy from, if the client named one.
    pub fn branch(&self) -> Option<&String> {
        self.branch.as_ref()
    }
    /// Whether the copy repeats everything, random numbers and secrets included.
    pub fn exact(&self) -> bool {
        self.exact
    }
    /// Whether a copy that repeats its random numbers is refused.
    pub fn strict(&self) -> bool {
        self.strict
    }
    /// How many copies, if the client said.
    pub fn count(&self) -> Option<u64> {
        self.count
    }
    /// The limits the client asked for.
    pub fn limits(&self) -> &LimitAsk {
        &self.limits
    }
    /// The network policy as the client wrote it, if any.
    pub fn network(&self) -> Option<&NetworkWish> {
        self.network.as_ref()
    }
}
