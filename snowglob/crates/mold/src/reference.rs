//! Image references (`[registry/]repository[:tag][@digest]`) and content digests.
use crate::error::{Error, Result};
use crate::registry::Auth;
use sha2::{Digest as _, Sha256, Sha512};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Algo {
    Sha256,
    Sha512,
}

/// A validated content digest; `hex` is lowercase and of the right length, so it is safe in paths.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Digest {
    pub algo: Algo,
    pub hex: String,
}

impl Digest {
    pub fn parse(s: &str) -> Result<Digest> {
        let bad = || Error::Protocol(format!("invalid digest {:?}", clip(s)));
        let (a, hex) = s.split_once(':').ok_or_else(bad)?;
        let (algo, len) = match a {
            "sha256" => (Algo::Sha256, 64),
            "sha512" => (Algo::Sha512, 128),
            _ => return Err(bad()),
        };
        if hex.len() != len || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(bad());
        }
        Ok(Digest { algo, hex: hex.to_string() })
    }
    pub fn of(data: &[u8]) -> Digest {
        let mut h = Hasher::new(Algo::Sha256);
        h.update(data);
        h.finish()
    }
    /// Check `data` against this digest.
    pub fn verify(&self, data: &[u8]) -> Result<()> {
        let mut h = Hasher::new(self.algo);
        h.update(data);
        self.expect(h.finish())
    }
    pub(crate) fn expect(&self, actual: Digest) -> Result<()> {
        if *self == actual {
            return Ok(());
        }
        Err(Error::DigestMismatch { expected: self.to_string(), actual: actual.to_string() })
    }
    pub fn algo_name(&self) -> &'static str {
        match self.algo {
            Algo::Sha256 => "sha256",
            Algo::Sha512 => "sha512",
        }
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.algo_name(), self.hex)
    }
}

pub(crate) enum Hasher {
    S256(Sha256),
    S512(Sha512),
}

impl Hasher {
    pub fn new(a: Algo) -> Hasher {
        match a {
            Algo::Sha256 => Hasher::S256(Sha256::new()),
            Algo::Sha512 => Hasher::S512(Sha512::new()),
        }
    }
    pub fn update(&mut self, d: &[u8]) {
        match self {
            Hasher::S256(h) => h.update(d),
            Hasher::S512(h) => h.update(d),
        }
    }
    pub fn finish(self) -> Digest {
        fn hex(b: &[u8]) -> String {
            b.iter().map(|x| format!("{x:02x}")).collect()
        }
        match self {
            Hasher::S256(h) => Digest { algo: Algo::Sha256, hex: hex(&h.finalize()) },
            Hasher::S512(h) => Digest { algo: Algo::Sha512, hex: hex(&h.finalize()) },
        }
    }
}

/// Shorten untrusted text for error messages.
pub(crate) fn clip(s: &str) -> String {
    if s.chars().count() <= 120 {
        s.to_string()
    } else {
        s.chars().take(120).chain("...".chars()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// Lowercase `host[:port]`; `docker.io` for Docker Hub.
    pub registry: String,
    /// `library/alpine`, `org/team/app`, ...
    pub repository: String,
    /// Set unless only a digest was given.
    pub tag: Option<String>,
    pub digest: Option<Digest>,
}

impl Reference {
    pub fn parse(s: &str) -> Result<Reference> {
        let bad = |why: &str| Error::InvalidReference(format!("{:?}: {why}", clip(s)));
        if s.is_empty() || s.len() > 1024 {
            return Err(bad("empty or too long"));
        }
        let (rest, digest) = match s.split_once('@') {
            Some((r, d)) => (r, Some(Digest::parse(d).map_err(|_| bad("bad digest"))?)),
            None => (s, None),
        };
        // A ':' after the last '/' separates the tag; an earlier one belongs to the registry port.
        let name_start = rest.rfind('/').map_or(0, |i| i + 1);
        let (name, tag) = match rest[name_start..].find(':') {
            Some(i) => (&rest[..name_start + i], Some(&rest[name_start + i + 1..])),
            None => (rest, None),
        };
        if let Some(t) = tag {
            let ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-');
            if t.is_empty() || t.len() > 128 || !t.bytes().all(ok) || t.starts_with(['.', '-']) {
                return Err(bad("bad tag"));
            }
        }
        let (registry, repo) = match name.split_once('/') {
            Some((h, r)) if h == "localhost" || h.contains(['.', ':', '[']) => (h.to_ascii_lowercase(), r),
            _ => ("docker.io".to_string(), name),
        };
        let registry = match registry.as_str() {
            "index.docker.io" | "registry-1.docker.io" | "registry.hub.docker.com" => "docker.io".to_string(),
            _ => registry,
        };
        if !valid_host(&registry) {
            return Err(bad("bad registry host"));
        }
        if repo.is_empty() || repo.len() > 255 || !repo.split('/').all(valid_component) {
            return Err(bad("bad repository name (must be lowercase)"));
        }
        let repository = if registry == "docker.io" && !repo.contains('/') { format!("library/{repo}") } else { repo.to_string() };
        let tag = match (tag, &digest) {
            (Some(t), _) => Some(t.to_string()),
            (None, Some(_)) => None,
            (None, None) => Some("latest".to_string()),
        };
        Ok(Reference { registry, repository, tag, digest })
    }

    /// Host to contact (Docker Hub's API host differs from its name).
    pub fn api_host(&self) -> &str {
        if self.registry == "docker.io" {
            "registry-1.docker.io"
        } else {
            &self.registry
        }
    }

    /// Host to contact if Docker Hub has a mirror. Credentials for Docker Hub never go to a mirror.
    pub fn host_for<'a>(&'a self, auth: &Auth, docker_mirror: Option<&'a str>) -> &'a str {
        match (docker_mirror, auth) {
            (Some(m), Auth::Anonymous) if self.registry == "docker.io" => m,
            _ => self.api_host(),
        }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.registry, self.repository)?;
        if let Some(t) = &self.tag {
            write!(f, ":{t}")?;
        }
        if let Some(d) = &self.digest {
            write!(f, "@{d}")?;
        }
        Ok(())
    }
}

pub(crate) fn valid_host(h: &str) -> bool {
    let (host, port) = if let Some(r) = h.strip_prefix('[') {
        let Some((v6, port)) = r.split_once(']') else { return false };
        if v6.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        match port.strip_prefix(':') {
            Some(p) => ("v6", Some(p)),
            None if port.is_empty() => ("v6", None),
            None => return false,
        }
    } else {
        match h.split_once(':') {
            Some((a, p)) => (a, Some(p)),
            None => (h, None),
        }
    };
    if port.is_some_and(|p| !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().map_or(true, |n| n == 0)) {
        return false;
    }
    host.len() <= 253
        && host.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// `[a-z0-9]+((\.|_|__|-+)[a-z0-9]+)*`
fn valid_component(c: &str) -> bool {
    let alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let b = c.as_bytes();
    if b.is_empty() || !alnum(b[0]) || !alnum(b[b.len() - 1]) {
        return false;
    }
    b.split(|&x| alnum(x)).all(|sep| matches!(sep, b"" | b"." | b"_" | b"__") || sep.iter().all(|&x| x == b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_forms() {
        let r = |s: &str| Reference::parse(s).unwrap();
        assert_eq!(r("alpine").to_string(), "docker.io/library/alpine:latest");
        assert_eq!(r("postgres:17-alpine").to_string(), "docker.io/library/postgres:17-alpine");
        assert_eq!(r("grafana/loki").to_string(), "docker.io/grafana/loki:latest");
        assert_eq!(r("docker.io/alpine:3").repository, "library/alpine");
        assert_eq!(r("alpine").api_host(), "registry-1.docker.io");
        assert_eq!(r("localhost:5000/a/b:t").registry, "localhost:5000");
        assert_eq!(r("[::1]:5000/a").registry, "[::1]:5000");
        assert_eq!(r("ghcr.io/a/b__c/d-e.f").repository, "a/b__c/d-e.f");
        let d = format!("ghcr.io/a/b@sha256:{}", "a".repeat(64));
        assert_eq!(r(&d).to_string(), d);
        assert_eq!(r(&d).tag, None);
        let td = format!("ghcr.io/a/b:v1@sha256:{}", "a".repeat(64));
        assert_eq!(r(&td).tag.as_deref(), Some("v1"));
    }

    #[test]
    fn rejects() {
        for s in [
            "",
            ":",
            "a:",
            "Alpine",
            "a//b",
            "../x",
            "ghcr.io/",
            "ghcr.io/../etc",
            "a@sha256:zz",
            "a:b:c",
            "x.y:99999/a",
            "x.y:0/a",
            "user@host/a",
            "a b",
            "a/.b",
            "a/b.",
            "a___b",
            "é",
            "ghcr.io/a?x=1",
            "x.y/a#b",
            "a:t/../../v2",
            "[zz]/a",
            "h.x:+80/a",
        ] {
            assert!(Reference::parse(s).is_err(), "{s:?}");
        }
    }
}
