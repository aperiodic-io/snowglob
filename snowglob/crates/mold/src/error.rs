use std::fmt;

/// Everything that can go wrong while pulling. Messages never contain credentials or query strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidReference(String),
    /// The image exists but not for the wanted platform.
    PlatformMissing {
        wanted: String,
        available: Vec<String>,
    },
    NotFound(String),
    Unauthorized(String),
    /// The registry answered with an unexpected status.
    Http {
        status: u16,
        url: String,
    },
    /// Connection, TLS, proxy or timeout failure.
    Transport(String),
    DigestMismatch {
        expected: String,
        actual: String,
    },
    /// A configured limit would be exceeded.
    Limit(String),
    /// Refused by network policy (allowlist, private address, plain HTTP).
    Policy(String),
    /// The registry sent something malformed.
    Protocol(String),
    /// A layer archive is malformed or uses paths that leave the root.
    Layer(String),
    Unsupported(String),
    /// The filesystem refused an operation; the number is a Linux errno.
    Fs {
        path: String,
        errno: i32,
    },
    Io(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidReference(s) => write!(f, "invalid image reference: {s}"),
            Error::PlatformMissing { wanted, available } => write!(
                f,
                "image is not available for {wanted}; available platforms: {}",
                if available.is_empty() { "none".to_string() } else { available.join(", ") }
            ),
            Error::NotFound(s) => write!(f, "not found: {s}"),
            Error::Unauthorized(s) => write!(f, "access denied: {s}"),
            Error::Http { status, url } => write!(f, "registry returned HTTP {status} for {url}"),
            Error::Transport(s) => write!(f, "network error: {s}"),
            Error::DigestMismatch { expected, actual } => {
                write!(f, "digest mismatch: expected {expected}, got {actual}")
            }
            Error::Limit(s) => write!(f, "limit exceeded: {s}"),
            Error::Policy(s) => write!(f, "refused by policy: {s}"),
            Error::Protocol(s) => write!(f, "malformed registry response: {s}"),
            Error::Layer(s) => write!(f, "malformed layer: {s}"),
            Error::Unsupported(s) => write!(f, "unsupported: {s}"),
            Error::Fs { path, errno } => write!(f, "filesystem error {errno} at {path}"),
            Error::Io(s) => write!(f, "I/O error: {s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e.to_string())
    }
}
