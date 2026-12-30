//! The console's own requests: signing in and out, keys, the playground, bursts, and the address of the console.
use super::{body, fail, text, Fail};
use crate::json::J;

/// The token of `POST /api/console/login`, if the body has one as a string.
pub fn login(b: &[u8]) -> Result<Option<String>, Fail> {
    Ok(token(&body(b, &["token"])?).map(String::from))
}
/// The key that signing in shows. The front, which chooses the tenant by it, and the server, which signs in with it, both read it
/// here: if each read it for itself, one could see another key than the other.
pub fn token(b: &J) -> Option<&str> {
    b.get("token").str()
}
/// The label of a new key: at most 80 characters, `default` if there is none.
pub fn key_label(b: &[u8]) -> Result<String, Fail> {
    key_ask(b).map(|k| k.0)
}
/// The label of a new key, and whether it may manage its tenant (`"manage": true`; without it, it doesn't).
pub fn key_ask(b: &[u8]) -> Result<(String, bool), Fail> {
    let j = body(b, &["label", "manage"])?;
    let manage = match j.get("manage") {
        J::Null => false,
        J::Bool(m) => *m,
        _ => return fail(400, "'manage' must be true or false"),
    };
    Ok((j.get("label").str().unwrap_or("default").chars().take(80).collect(), manage))
}
/// Code for the playground, and the session it runs in: one for this request only if none is named.
/// Code for the playground, and the session it runs in: one for this request only if none is named. The fields are private: only
/// `playground` builds one, so the code has been checked at the door.
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::console::Play;
/// let p = Play { code: "1".into(), session: None };
/// ```
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::console::Play;
/// fn f(mut p: Play) { p.code = "rm -rf /".into(); }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Play {
    code: String,
    session: Option<String>,
}
pub fn playground(b: &[u8]) -> Result<Play, Fail> {
    let b = body(b, &["code", "session_id"])?;
    playground_of(&b)
}
fn playground_of(b: &J) -> Result<Play, Fail> {
    let code = b.get("code").str().ok_or((400, "'code' is required".to_string()))?;
    Ok(Play { code: code.into(), session: text(b, "session_id")? })
}
impl Play {
    /// The code to run.
    pub fn code(&self) -> &str {
        &self.code
    }
    /// The session it runs in, if one is named.
    pub fn session(&self) -> Option<&String> {
        self.session.as_ref()
    }
}
/// How many machines a burst boots: 100 unless the body says, at least 1 and at most `most`.
pub fn burst(b: &[u8], most: u64) -> Result<usize, Fail> {
    Ok(burst_of(&body(b, &["count"])?, most))
}
fn burst_of(b: &J, most: u64) -> usize {
    b.get("count").u64().unwrap_or(100).clamp(1, most) as usize
}

/// The address in `--public-url` as browsers write it in `Origin`: small letters, and no port if it is the usual one.
pub fn public_origin(url: &str) -> Result<String, String> {
    let bad = |why: &str| Err(format!("--public-url wants an address like https://snowglob.example.com or http://10.0.0.7:8787: {why}"));
    let url = url.to_ascii_lowercase();
    let Some((scheme @ ("http" | "https"), rest)) = url.split_once("://") else {
        return bad("it begins with neither https:// nor http://");
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = match rest.rsplit_once(':') {
        // The colons of an IPv6 address are between brackets.
        Some((h, p)) if !p.contains(']') => (h, Some(p)),
        _ => (rest, None),
    };
    let name = |h: &str| !h.is_empty() && h.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c));
    let host = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(six) => match six.parse::<std::net::Ipv6Addr>() {
            Ok(a) => format!("[{a}]"),
            Err(_) => return bad("this is no IPv6 address"),
        },
        None if name(host) => host.to_string(),
        None => return bad("only a host and a port may follow, no path and no user; names beyond ASCII as xn--..."),
    };
    let usual = if scheme == "https" { 443 } else { 80 };
    match port.map(|p| p.bytes().all(|c| c.is_ascii_digit()).then(|| p.parse::<u16>().ok()).flatten()) {
        Some(None | Some(0)) => bad("the port is a number up to 65535"),
        Some(Some(p)) if p != usual => Ok(format!("{scheme}://{host}:{p}")),
        _ => Ok(format!("{scheme}://{host}")),
    }
}
