//! `PUT` and `DELETE /v1/sessions/NAME/services/PORT`: whether a service may sleep through its timers, and stopping it.
use super::{body, fail, Fail};
use crate::json::J;

/// The body of `PUT .../services/PORT`.
pub fn timers(port: &str, b: &[u8]) -> Result<(u16, bool), Fail> {
    let b = body(b, &["sleep_through_timers"])?;
    match (port.parse::<u16>(), b.get("sleep_through_timers")) {
        (Ok(port), J::Bool(on)) => Ok((port, *on)),
        _ => fail(400, "give a port and 'sleep_through_timers' as true or false"),
    }
}
/// The port of `DELETE .../services/PORT`: a number, or `all` (None).
pub fn which(port: &str) -> Result<Option<u16>, Fail> {
    match port {
        "all" => Ok(None),
        p => Ok(Some(p.parse().map_err(|_| (400, "port must be a number or 'all'".to_string()))?)),
    }
}
