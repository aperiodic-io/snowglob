//! Host names in one canonical form, so that two spellings can never be judged differently.
use std::fmt;
use std::sync::Arc;

/// A lower-case ASCII host name of at least two labels, without the trailing dot, that cannot be
/// mistaken for an address.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(Arc<str>);

impl Name {
    pub fn parse(s: &[u8]) -> Option<Name> {
        let s = s.strip_suffix(b".").unwrap_or(s);
        if s.is_empty() || s.len() > 253 {
            return None;
        }
        let label = |l: &[u8]| {
            (1..=63).contains(&l.len())
                && l.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
                && l[0] != b'-'
                && l[l.len() - 1] != b'-'
        };
        let labels: Vec<&[u8]> = s.split(|c| *c == b'.').collect();
        // `inet_aton` takes 127.1 and 0x7f.1; a last label like that makes it a number for somebody.
        let last = labels[labels.len() - 1];
        if labels.len() < 2 || !labels.iter().all(|l| label(l)) || last[0].is_ascii_digit() {
            return None;
        }
        Some(Name(String::from_utf8(s.to_ascii_lowercase()).ok()?.into()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// True if `self` is exactly one label below `suffix`.
    pub fn directly_under(&self, suffix: &Name) -> bool {
        self.0.split_once('.').is_some_and(|(_, rest)| rest == &*suffix.0)
    }
}
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_form_per_name() {
        for s in ["PyPI.org", "pypi.org.", "pypi.ORG."] {
            assert_eq!(Name::parse(s.as_bytes()).unwrap().as_str(), "pypi.org");
        }
    }
    #[test]
    fn refuses_what_is_not_a_plain_name() {
        for s in [
            "",
            ".",
            "..",
            "localhost",
            "metadata",
            "a..b",
            ".a.b",
            "a.b..",
            "-a.b",
            "a-.b",
            "a b.c",
            "a.b/c",
            "a.b:80",
            "user@a.b",
            "a.b\0.c",
            "pypi.org\n",
            "b\u{fc}cher.example",
            "127.0.0.1",
            "127.1",
            "1.0x7f",
            "0x7f.0x1",
            "a.123",
            "[::1]",
            "*.a.b",
        ] {
            assert_eq!(Name::parse(s.as_bytes()), None, "{s:?}");
        }
        assert!(Name::parse(format!("{}.org", "a".repeat(64)).as_bytes()).is_none());
        assert!(Name::parse("a.".repeat(127).as_bytes()).is_some());
        assert!(Name::parse(format!("{}b", "a.".repeat(127)).as_bytes()).is_none());
    }
    #[test]
    fn wildcards_cover_one_label() {
        let n = |s: &str| Name::parse(s.as_bytes()).unwrap();
        assert!(n("a.cdn.example").directly_under(&n("cdn.example")));
        for s in ["cdn.example", "a.b.cdn.example", "acdn.example", "a.cdn.example.org"] {
            assert!(!n(s).directly_under(&n("cdn.example")), "{s}");
        }
    }
}
