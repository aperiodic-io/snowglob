use std::fmt;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a build failed, with what the machine had to say about it.
#[derive(Clone, Debug, Default)]
pub struct Error {
    /// `FILE:LINE: step 3 of 7, migrations/002.sql`, if a step is to blame.
    pub at: Option<String>,
    pub message: String,
    /// Headed blocks of output and state, most useful first.
    pub details: Vec<(String, String)>,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Error {
        Error { message: message.into(), ..Error::default() }
    }
    pub fn with(mut self, head: impl Into<String>, body: impl Into<String>) -> Error {
        let body = body.into();
        if !body.trim().is_empty() {
            self.details.push((head.into(), body));
        }
        self
    }
    pub(crate) fn at(mut self, at: impl Into<String>) -> Error {
        self.at.get_or_insert_with(|| at.into());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(a) = &self.at {
            write!(f, "{a}: ")?;
        }
        f.write_str(&self.message)?;
        for (head, body) in &self.details {
            write!(f, "\n--- {head}")?;
            for l in body.trim_end().lines() {
                // Guest output must not move the cursor or change colours in the operator's terminal.
                let l: String = l.chars().map(|c| if c.is_control() && c != '\t' { '\u{fffd}' } else { c }).collect();
                write!(f, "\n    {l}")?;
            }
        }
        Ok(())
    }
}
impl std::error::Error for Error {}

impl From<snowglob_mold::Error> for Error {
    fn from(e: snowglob_mold::Error) -> Error {
        Error::new(e.to_string())
    }
}
