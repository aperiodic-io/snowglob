//! `POST /v1/sessions` and what other routes share with it: names, variables, templates, limits and the network of a session.
use super::routes::NOT_YOURS;
use super::{body, fail, only, text, Fail, Name};
use crate::json::J;

pub const CREATE: &[&str] = &["session_id", "template", "env", "expires_after_s", "limits", "network"];
const LIMITS: &[&str] = &["cpu_s", "max_lifetime_s", "output_kib", "stored_mib"];
const BAD_NAME: &str = "'session_id' must be 1-64 letters, digits, '-', '_' or '.'";

/// Variables of a command or a session: names that are not empty and have neither `=` nor NUL, values without NUL.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Env(Vec<(String, String)>);
impl Env {
    pub fn of(b: &J) -> Result<Env, Fail> {
        let env = b.get("env").str_map().ok_or((400, "'env' must be an object of strings".to_string()))?;
        let ok = |k: &str, v: &str| !k.is_empty() && !k.contains(['=', '\0']) && !v.contains('\0');
        if env.iter().all(|(k, v)| ok(k, v)) {
            Ok(Env(env))
        } else {
            fail(400, "invalid variable name or value in 'env'")
        }
    }
    pub fn pairs(&self) -> &[(String, String)] {
        &self.0
    }
    pub fn into_pairs(self) -> Vec<(String, String)> {
        self.0
    }
}

/// The name of the template a session is to be made of. Whether there is one of that name the server knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateWish(String);
impl TemplateWish {
    /// The default, unless the body names another; a demo token only has the default.
    pub fn of(b: &J, demo: bool) -> Result<TemplateWish, Fail> {
        match b.get("template") {
            J::Null => Ok(TemplateWish("default".into())),
            // The control of a test (PK_DEMO=template): a visitor names any template, as S2 of the first outside review found it.
            v if demo && v.str() != Some("default") && snowglob_flake::switch("PK_DEMO").map_or(true, |v| v != "template") => {
                fail(403, "demo tokens only use the template 'default'")
            }
            v => Ok(TemplateWish(v.str().ok_or((400, "'template' must be a string".to_string()))?.into())),
        }
    }
    pub fn default_one() -> TemplateWish {
        TemplateWish("default".into())
    }
    pub fn name(&self) -> &str {
        &self.0
    }
}

/// One of the limits a client may set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    CpuS,
    LifeS,
    OutputKib,
    StoredMib,
}
/// The limits a request asks for, to be put on top of what a session has (`expires_after_s` is never inherited: a copy is often
/// made to be kept). Each value is 1 to 2^32 - 1; `idle_s` 0 (none) or 1 to a year.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LimitAsk {
    idle_s: u64,
    set: Vec<(Limit, u64)>,
}
impl LimitAsk {
    pub fn of(b: &J) -> Result<LimitAsk, Fail> {
        let idle_s = match b.get("expires_after_s") {
            J::Null => 0,
            v => v.u64().filter(|v| (1..=31_536_000).contains(v)).ok_or((400, "'expires_after_s' must be 1 to 31536000".to_string()))?,
        };
        let l = match b.get("limits") {
            J::Null => return Ok(LimitAsk { idle_s, set: vec![] }),
            J::Obj(l) => l,
            _ => return fail(400, "'limits' must be an object"),
        };
        only(b.get("limits"), "limits.", LIMITS)?;
        let mut set = vec![];
        for (k, v) in l {
            let which = match k.as_str() {
                "cpu_s" => Limit::CpuS,
                "max_lifetime_s" => Limit::LifeS,
                "output_kib" => Limit::OutputKib,
                "stored_mib" => Limit::StoredMib,
                _ => continue,
            };
            set.push((
                which,
                v.u64().filter(|v| (1..1 << 32).contains(v)).ok_or((400, format!("limit '{k}' must be a positive integer")))?,
            ));
        }
        Ok(LimitAsk { idle_s, set })
    }
    /// Seconds without use after which the session goes; 0: never.
    pub fn idle_s(&self) -> u64 {
        self.idle_s
    }
    /// In the order of the body; a limit named twice counts as it came last.
    pub fn set(&self) -> &[(Limit, u64)] {
        &self.set
    }
}

/// The longest policy a session may ask for, as JSON. The broker takes all of a session's, its ancestors' included, in 1 MiB.
pub const NETWORK_MAX: usize = 64 << 10;
/// The policy of a session as the client wrote it, an object; the network crate reads it itself and refuses what it does not know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkWish(String);
impl NetworkWish {
    pub fn of(b: &J) -> Result<Option<NetworkWish>, Fail> {
        match b.get("network") {
            J::Null => Ok(None),
            o @ J::Obj(_) => {
                let t = o.to_string();
                if t.len() > NETWORK_MAX {
                    return fail(400, "'network' is longer than 64 KiB");
                }
                Ok(Some(NetworkWish(t)))
            }
            _ => fail(400, "'network' must be an object"),
        }
    }
    pub fn text(&self) -> &str {
        &self.0
    }
    pub fn into_text(self) -> String {
        self.0
    }
}

/// What a new session is to be. The fields are private: only `parse`, `missing`, `named` and `plain` build one, so every value
/// has been checked at the door. Trying to build one directly, or to change a field after it, does not compile:
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::sessions::{Create, Env, TemplateWish, LimitAsk};
/// let c = Create {
///     name: None,
///     env: Env::default(),
///     template: TemplateWish::default_one(),
///     limits: LimitAsk::default(),
///     network: None,
/// };
/// ```
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::sessions::Create;
/// fn f(mut c: Create) { c.network = None; }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Create {
    name: Option<Name>,
    env: Env,
    template: TemplateWish,
    limits: LimitAsk,
    network: Option<NetworkWish>,
}
impl Create {
    /// The body of `POST /v1/sessions`. `demo`: asked with a demo token, which names only sessions beginning with `demo-`.
    pub fn parse(b: &[u8], demo: bool) -> Result<Create, Fail> {
        let b = body(b, CREATE)?;
        let name = match text(&b, "session_id")? {
            None => None,
            Some(n) => Some(Name::new(&n).ok_or((400, BAD_NAME.to_string()))?),
        };
        let (env, template) = (Env::of(&b)?, TemplateWish::of(&b, demo)?);
        if demo && name.as_ref().is_some_and(|n| !n.starts_with("demo-")) {
            return fail(403, NOT_YOURS);
        }
        Ok(Create { name, env, template, limits: LimitAsk::of(&b)?, network: NetworkWish::of(&b)? })
    }
    /// A session as `create_if_missing` makes one: of this name and the template of the body `b`, and nothing else.
    pub fn missing(name: &str, b: &J, demo: bool) -> Result<Create, Fail> {
        let name = Name::new(name).ok_or((400, BAD_NAME.to_string()))?;
        let template = TemplateWish::of(b, demo)?;
        if demo && !name.starts_with("demo-") {
            return fail(403, NOT_YOURS);
        }
        Ok(Create { name: Some(name), template, ..Create::plain() })
    }
    /// A session of this name and the default template, as the playground of the console makes one.
    pub fn named(name: &str, demo: bool) -> Result<Create, Fail> {
        Create::missing(name, &J::Null, demo)
    }
    /// One of the default template with nothing set, as a client of the socket gets.
    pub fn plain() -> Create {
        Create { name: None, env: Env::default(), template: TemplateWish::default_one(), limits: LimitAsk::default(), network: None }
    }
    /// The name the client asked for, if any.
    pub fn name(&self) -> Option<&Name> {
        self.name.as_ref()
    }
    /// The variables of the session.
    pub fn env(&self) -> &Env {
        &self.env
    }
    /// The template the session is to be made of.
    pub fn template(&self) -> &TemplateWish {
        &self.template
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
