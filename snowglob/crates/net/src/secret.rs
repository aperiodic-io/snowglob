//! A key that the host adds to requests and the guest never sees.
use serde::Deserialize;
use std::fmt;
use std::path::Path;
use zeroize::Zeroizing;

use crate::Name;

/// One entry of `secrets` in the operator's file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    name: String,
    host: String,
    file: std::path::PathBuf,
    header: Option<String>,
    format: Option<String>,
    basic: Option<String>,
    methods: Option<Vec<String>>,
    paths: Option<Vec<String>>,
    port: Option<u16>,
}

pub struct Secret {
    pub name: String,
    pub host: Name,
    /// Where the real server listens, with TLS.
    pub port: u16,
    /// Lower case.
    pub(crate) header: String,
    pub(crate) value: Zeroizing<String>,
    /// Must never appear in a response, however it is written.
    pub(crate) needles: Vec<Zeroizing<Vec<u8>>>,
    methods: Option<Vec<String>>,
    paths: Option<Vec<String>>,
}
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Secret({} for {})", self.name, self.host)
    }
}

pub(crate) fn token(b: &[u8]) -> bool {
    !b.is_empty() && b.iter().all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(c))
}

impl Secret {
    /// Read the secret's file, which others on the host must not be able to read.
    pub(crate) fn load(e: Entry) -> Result<Secret, String> {
        use std::os::unix::fs::PermissionsExt;
        let at = |m: &str| format!("secret {}: {}: {m}", e.name, e.file.display());
        let read = |p: &Path| {
            let mode = std::fs::metadata(p)?.permissions().mode();
            Ok::<_, std::io::Error>((mode, Zeroizing::new(std::fs::read_to_string(p)?)))
        };
        let (mode, text) = read(&e.file).map_err(|x| at(&x.to_string()))?;
        if mode & 0o007 != 0 {
            return Err(at("everybody may read this file; use chmod 600"));
        }
        Secret::new(e, text.trim_end_matches(['\r', '\n']))
    }
    pub(crate) fn new(e: Entry, key: &str) -> Result<Secret, String> {
        let bad = |m: &str| Err(format!("secret {}: {m}", e.name));
        let Some(host) = Name::parse(e.host.as_bytes()) else { return bad("not a host name (wildcards are not possible here)") };
        // Short keys would be found in innocent responses, and are guessable anyway.
        if key.len() < 8 || !key.bytes().all(|c| (0x21..0x7f).contains(&c)) {
            return bad("the key must be at least 8 printable ASCII characters without spaces");
        }
        let header = e.header.as_deref().unwrap_or("authorization").to_ascii_lowercase();
        let reserved = [
            "host",
            "content-length",
            "transfer-encoding",
            "connection",
            "cookie",
            "expect",
            "te",
            "trailer",
            "upgrade",
            "accept-encoding",
        ];
        if !token(header.as_bytes()) || reserved.contains(&&*header) {
            return bad("this header cannot carry a key");
        }
        let (sent, value) = match (&e.basic, &e.format) {
            (Some(_), Some(_)) => return bad("give either \"format\" or \"basic\""),
            (Some(u), None) => {
                if u.contains(':') || !u.bytes().all(|c| (0x21..0x7f).contains(&c)) {
                    return bad("bad user name in \"basic\"");
                }
                let b = Zeroizing::new(base64(format!("{u}:{key}").as_bytes()));
                (b.clone(), format!("Basic {}", *b))
            }
            (None, f) => {
                let f = f.as_deref().unwrap_or("Bearer {}");
                if f.matches("{}").count() != 1 || !f.bytes().all(|c| (0x20..0x7f).contains(&c)) {
                    return bad("\"format\" needs exactly one {}");
                }
                (Zeroizing::new(key.to_string()), f.replace("{}", key))
            }
        };
        let methods = e.methods;
        if methods
            .iter()
            .flatten()
            .any(|m| !m.bytes().all(|c| c.is_ascii_uppercase()) || m.is_empty() || ["CONNECT", "TRACE"].contains(&&**m))
        {
            return Err(format!("secret {}: bad method", e.name));
        }
        if e.paths.iter().flatten().any(|p| !p.starts_with('/') || !clean(p)) {
            return Err(format!("secret {}: bad path", e.name));
        }
        let port = e.port.unwrap_or(443);
        if port == 0 || port == 80 {
            return Err(format!("secret {}: bad port", e.name));
        }
        let mut needles: Vec<Zeroizing<Vec<u8>>> = Vec::new();
        // Some leave out what base64 ends with.
        // And some write it URL-safe.
        let safe = sent.trim_end_matches('=').replace('+', "-").replace('/', "_");
        for n in [key, sent.trim_end_matches('='), &safe] {
            if !needles.iter().any(|x| ***x == *n.as_bytes()) {
                needles.push(Zeroizing::new(n.into()));
            }
        }
        Ok(Secret { name: e.name, host, port, header, value: Zeroizing::new(value), needles, methods, paths: e.paths })
    }
    /// Whether only some methods or paths may carry the key.
    pub(crate) fn ruled(&self) -> bool {
        self.methods.is_some() || self.paths.is_some()
    }
    /// Whether a request may carry the key. `target` is the request target, starting with a slash.
    pub(crate) fn permits(&self, method: &str, target: &str) -> Result<(), &'static str> {
        if method == "CONNECT" || method == "TRACE" || self.methods.as_ref().is_some_and(|l| !l.iter().any(|m| m == method)) {
            return Err("method not allowed");
        }
        let Some(paths) = &self.paths else { return Ok(()) };
        let path = target.split_once('?').map_or(target, |p| p.0);
        if !clean(path) {
            return Err("path not in plain form");
        }
        let hit = paths.iter().any(|p| if p.ends_with('/') { path.starts_with(&**p) } else { path == p });
        if hit {
            Ok(())
        } else {
            Err("path not allowed")
        }
    }
}

/// True if no server can read the path as a different one.
fn clean(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    !["//", "\\", ";", "#", "%2e", "%2f", "%5c", "%25", "%00", "%3b"].iter().any(|b| l.contains(b))
        && !l.split('/').any(|s| s == "." || s == "..")
}
fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { T[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// A secret for the fuzz targets, like the one the tests of `http.rs` use.
#[doc(hidden)]
pub fn fuzz_secret() -> std::sync::Arc<Secret> {
    let j = r#"{"name":"k","host":"api.example.com","file":"/x"}"#;
    std::sync::Arc::new(Secret::new(serde_json::from_str(j).expect("entry"), "sk-0123456789").expect("secret"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn secret(more: &str) -> Result<Secret, String> {
        let j = format!(r#"{{"name":"k","host":"api.example.com","file":"/x"{more}}}"#);
        Secret::new(serde_json::from_str(&j).map_err(|e| e.to_string())?, "sk-0123456789")
    }

    #[test]
    fn formats() {
        assert_eq!(&*secret("").unwrap().value, "Bearer sk-0123456789");
        assert_eq!(&*secret(r#","header":"X-Api-Key","format":"{}""#).unwrap().value, "sk-0123456789");
        let b = secret(r#","basic":"x-access-token""#).unwrap();
        assert_eq!(&*b.value, "Basic eC1hY2Nlc3MtdG9rZW46c2stMDEyMzQ1Njc4OQ==");
        assert_eq!(b.needles.len(), 2, "key, base64");
        assert_eq!([base64(b"a"), base64(b"ab"), base64(b"abc")], ["YQ==", "YWI=", "YWJj"]);
    }
    #[test]
    fn refuses_bad_entries() {
        for more in [
            r#","header":"host""#,
            r#","header":"a b""#,
            r#","header":"Transfer-Encoding""#,
            r#","format":"x""#,
            r#","format":"{}{}""#,
            r#","format":"{}\r\nx: y""#,
            r#","format":"{}","basic":"u""#,
            r#","basic":"a:b""#,
            r#","methods":["get"]"#,
            r#","methods":["TRACE"]"#,
            r#","paths":["v1"]"#,
            r#","paths":["/a/../b"]"#,
            r#","port":80"#,
            r#","port":0"#,
            r#","value":"inline""#,
        ] {
            assert!(secret(more).is_err(), "{more}");
        }
        let e = |h: &str| serde_json::from_str(&format!(r#"{{"name":"k","host":"{h}","file":"/x"}}"#)).unwrap();
        for h in ["*.example.com", "10.0.0.1", "localhost"] {
            assert!(Secret::new(e(h), "sk-0123456789").is_err(), "{h}");
        }
        for k in ["short", "with space in it", "line\r\nbreak: 1", ""] {
            assert!(Secret::new(e("a.example"), k).is_err(), "{k:?}");
        }
    }
    #[test]
    fn debug_does_not_show_the_key() {
        assert!(!format!("{:?}", secret("").unwrap()).contains("sk-"));
    }
    #[test]
    fn file_must_be_private() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("snowglob-net-secret-{}", std::process::id()));
        std::fs::write(&p, "sk-0123456789\n").unwrap();
        let load = || Secret::load(serde_json::from_str(&format!(r#"{{"name":"k","host":"a.example","file":{p:?}}}"#)).unwrap());
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load().unwrap_err().contains("chmod"));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(&*load().unwrap().value, "Bearer sk-0123456789");
        std::fs::remove_file(&p).unwrap();
        assert!(load().is_err());
    }
    #[test]
    fn methods_and_paths() {
        let s = secret(r#","methods":["POST"],"paths":["/v1/chat","/v1/files/"]"#).unwrap();
        for p in ["/v1/chat", "/v1/chat?x=../y", "/v1/files/", "/v1/files/a/b"] {
            assert_eq!(s.permits("POST", p), Ok(()), "{p}");
        }
        for p in [
            "/",
            "/v1/chat/",
            "/v1/chat/x",
            "/v1/chatx",
            "/v1/files",
            "/v1/files/../keys",
            "/v1/files/..",
            "/v1/files/%2e%2e/keys",
            "/v1/files/.%2E/keys",
            "/v1/files//../x",
            "/v1/files/..%2fkeys",
            "/v1/files/..\\keys",
            "/v1/files/%252e%252e/keys",
            "/v1/files/..;/keys",
            "/v1/files/a#b",
            "/V1/chat",
        ] {
            assert!(s.permits("POST", p).is_err(), "{p}");
        }
        assert!(s.permits("DELETE", "/v1/chat").is_err());
        assert!(secret("").unwrap().permits("TRACE", "/").is_err() && secret("").unwrap().permits("CONNECT", "/").is_err());
        assert!(secret("").unwrap().permits("DELETE", "/a%2fb").is_ok());
    }
}
