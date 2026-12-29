//! The tenant's own certificate authority, for the hosts that have a secret and for nothing else.
use rcgen::{BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::ServerConfig;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::Name;

/// Variables through which programs with a certificate bundle of their own can be pointed at the guest's.
pub const BUNDLE_ENV: &[&str] = &[
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "PIP_CERT",
    "NODE_EXTRA_CA_CERTS",
    "GIT_SSL_CAINFO",
    "CARGO_HTTP_CAINFO",
    "AWS_CA_BUNDLE",
    "DENO_CERT",
];
/// Certificates are made again after this long.
const FRESH: Duration = Duration::from_secs(24 * 3600);

pub struct Ca {
    pem: String,
    issuer: Issuer<'static, KeyPair>,
    made: Mutex<HashMap<Name, (Instant, Arc<ServerConfig>)>>,
}
fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

impl Ca {
    /// Machines keep the certificate in their files, so it must stay the same across restarts.
    pub fn load_or_create(dir: &Path) -> io::Result<Ca> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let (kp, cp) = (dir.join("ca.key"), dir.join("ca.crt"));
        match (std::fs::read_to_string(&kp), std::fs::read_to_string(&cp)) {
            (Ok(k), Ok(c)) => return Ca::from_pem(k, c),
            (Err(k), Err(c)) if k.kind() == io::ErrorKind::NotFound && c.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(other(format!("{}: ca.key and ca.crt must both be readable, or both be missing", dir.display()))),
        }
        let (key, cert) = Ca::generate()?;
        std::fs::create_dir_all(dir)?;
        for (p, text, mode) in [(&kp, &key, 0o600), (&cp, &cert, 0o644)] {
            let mut f = std::fs::File::options().write(true).create_new(true).mode(mode).open(p)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
        }
        Ca::from_pem(key, cert)
    }
    /// The same every time but for the dates, which do not matter to an issuer.
    fn params() -> CertificateParams {
        let mut p = CertificateParams::default();
        p.distinguished_name.push(DnType::CommonName, "snowglob");
        p.distinguished_name.push(DnType::OrganizationName, "snowglob sandbox: requests to this host pass through its operator");
        // May sign servers, not further authorities.
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let now = time::OffsetDateTime::now_utc();
        (p.not_before, p.not_after) = (now - time::Duration::days(30), now + time::Duration::days(3650));
        p
    }
    fn generate() -> io::Result<(String, String)> {
        let key = KeyPair::generate().map_err(other)?;
        let cert = Ca::params().self_signed(&key).map_err(other)?;
        Ok((key.serialize_pem(), cert.pem()))
    }
    fn from_pem(key: String, pem: String) -> io::Result<Ca> {
        CertificateDer::from_pem_slice(pem.as_bytes()).map_err(other)?;
        let issuer = Issuer::new(Ca::params(), KeyPair::from_pem(&key).map_err(other)?);
        Ok(Ca { pem, issuer, made: Mutex::default() })
    }
    /// For the guest's bundle of trusted certificates. Public.
    pub fn certificate(&self) -> &str {
        &self.pem
    }
    /// How to answer a guest that connects to `name` with TLS.
    pub(crate) fn server(&self, name: &Name) -> io::Result<Arc<ServerConfig>> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, c)) = made.get(name).filter(|m| m.0.elapsed() < FRESH) {
            return Ok(c.clone());
        }
        let mut p = CertificateParams::new(vec![name.as_str().to_string()]).map_err(other)?;
        p.distinguished_name.push(DnType::CommonName, "snowglob");
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        // Wide, because a guest's clock may be behind.
        let now = time::OffsetDateTime::now_utc();
        (p.not_before, p.not_after) = (now - time::Duration::days(29), now + time::Duration::days(60));
        let key = KeyPair::generate().map_err(other)?;
        let cert = p.signed_by(&key, &self.issuer).map_err(other)?;
        let provider = provider();
        let k = PrivateKeyDer::try_from(key.serialize_der()).map_err(other)?;
        let sign = provider.key_provider.load_private_key(k).map_err(other)?;
        let only = Only { name: name.clone(), key: Arc::new(CertifiedKey::new(vec![cert.der().clone()], sign)) };
        let mut c = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(other)?
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(only));
        c.alpn_protocols = vec![b"http/1.1".to_vec()];
        let c = Arc::new(c);
        made.insert(name.clone(), (Instant::now(), c.clone()));
        Ok(c)
    }
}

pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// Answers for exactly one server name.
#[derive(Debug)]
struct Only {
    name: Name,
    key: Arc<CertifiedKey>,
}
impl ResolvesServerCert for Only {
    fn resolve(&self, h: ClientHello) -> Option<Arc<CertifiedKey>> {
        let asked = h.server_name().and_then(|n| Name::parse(n.as_bytes()));
        (asked.as_ref() == Some(&self.name)).then(|| self.key.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_the_same_and_keeps_its_key_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("snowglob-net-ca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let a = Ca::load_or_create(&d).unwrap().certificate().to_string();
        assert_eq!(Ca::load_or_create(&d).unwrap().certificate(), a);
        assert_eq!(std::fs::metadata(d.join("ca.key")).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_file(d.join("ca.crt")).unwrap();
        assert!(Ca::load_or_create(&d).is_err(), "never replaced silently");
        std::fs::remove_dir_all(d).unwrap();
    }
}
