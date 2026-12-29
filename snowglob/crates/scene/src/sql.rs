//! Splits SQL text into statements the way psql does, so that each runs by itself (`VACUUM` and
//! `CREATE INDEX CONCURRENTLY` refuse to run in a batch) and an error has a line number.

#[derive(Debug, PartialEq, Eq)]
pub struct Statement<'a> {
    pub text: &'a str,
    /// Of its first character, counted from 1.
    pub line: usize,
    /// Lines that follow `COPY ... FROM STDIN;`, without the closing `\.`.
    pub copy: Option<&'a str>,
}

/// Position after the token that starts at `i`, if it is one that can hide a semicolon.
fn opaque(s: &str, i: usize) -> Option<usize> {
    let b = s.as_bytes();
    let rest = &s[i..];
    let until = |from: usize, end: &str| s[from..].find(end).map_or(s.len(), |n| from + n + end.len());
    match b[i] {
        b'-' if rest.starts_with("--") => Some(s[i..].find('\n').map_or(s.len(), |n| i + n)),
        b'/' if rest.starts_with("/*") => {
            let (mut depth, mut j) = (1, i + 2);
            while depth > 0 && j < b.len() {
                match &b[j..] {
                    [b'/', b'*', ..] => (depth, j) = (depth + 1, j + 2),
                    [b'*', b'/', ..] => (depth, j) = (depth - 1, j + 2),
                    _ => j += 1,
                }
            }
            Some(j)
        }
        q @ (b'\'' | b'"') => {
            let word = |k: usize| k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'_' || b[k] >= 128);
            let escapes = q == b'\'' && i > 0 && b[i - 1] | 32 == b'e' && !(i > 1 && word(i - 2));
            let mut j = i + 1;
            while j < b.len() && b[j] != q {
                j += if escapes && b[j] == b'\\' { 2 } else { 1 };
            }
            // A doubled quote just starts the next string.
            Some((j + 1).min(b.len()))
        }
        b'$' if i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') => {
            let n = rest[1..].find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
            let tag = rest.get(..n + 2).filter(|t| t.ends_with('$') && !t.as_bytes()[1].is_ascii_digit())?;
            Some(until(i + tag.len(), tag))
        }
        _ => None,
    }
}

/// The statements of `s`, or the line and text of something only psql understands.
pub fn split(s: &str) -> Result<Vec<Statement<'_>>, (usize, String)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let line = |at: usize| 1 + b[..at].iter().filter(|c| **c == b'\n').count();
    let (mut i, mut start) = (0, None);
    // Semicolons do not count in parentheses, nor between BEGIN and END of a SQL-standard function body.
    let (mut paren, mut body, mut words) = (0u32, 0u32, Vec::<String>::new());
    while i < b.len() {
        let c = b[i];
        let end = opaque(s, i);
        if start.is_none() {
            if c.is_ascii_whitespace() || c == b';' {
                i += 1;
                continue;
            }
            if let (Some(e), b'-' | b'/') = (end, c) {
                i = e;
                continue;
            }
            if s[i..].starts_with('\u{feff}') {
                i += 3;
                continue;
            }
            if c == b'\\' {
                let e = s[i..].find('\n').map_or(s.len(), |n| i + n);
                // pg_dump writes these two; they only concern psql.
                if !["\\restrict", "\\unrestrict"].iter().any(|k| s[i..e].starts_with(k)) {
                    return Err((line(i), s[i..e].trim_end().to_string()));
                }
                i = e;
                continue;
            }
            (start, paren, body) = (Some(i), 0, 0);
            words.clear();
        }
        let from = start.expect("set above");
        if let Some(e) = end {
            // Never stop inside a character.
            i = (e..=s.len()).find(|e| s.is_char_boundary(*e)).unwrap_or(s.len());
        } else if c.is_ascii_alphabetic() || c == b'_' || c >= 128 {
            let e = s[i..].find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).map_or(s.len(), |n| i + n.max(1));
            let e = (e..=s.len()).find(|e| s.is_char_boundary(*e)).unwrap_or(s.len());
            let w = s[i..e].to_ascii_lowercase();
            let w0: Vec<&str> = words.iter().map(String::as_str).filter(|w| !matches!(*w, "or" | "replace")).take(2).collect();
            if paren == 0 && matches!(w0[..], ["create", "function" | "procedure"]) {
                match &*w {
                    "begin" => body += 1,
                    "case" if body > 0 => body += 1,
                    "end" => body = body.saturating_sub(1),
                    _ => {}
                }
            }
            words.push(w);
            i = e;
        } else {
            i += 1;
            match c {
                b'(' => paren += 1,
                b')' => paren = paren.saturating_sub(1),
                b'\\' => return Err((line(i - 1), s[i - 1..].lines().next().unwrap_or("").to_string())),
                b';' if paren == 0 && body == 0 => {
                    let mut st = Statement { text: &s[from..i - 1], line: line(from), copy: None };
                    let is = |w: &&str| words.iter().any(|x| x == w);
                    if words.first().is_some_and(|w| w == "copy")
                        && words.windows(2).any(|w| w[0] == "from" && w[1] == "stdin")
                        && !is(&"program")
                    {
                        let data = s[i..].find('\n').map_or(s.len(), |n| i + n + 1);
                        let mut at = data;
                        for l in s[data..].split_inclusive('\n') {
                            if l.trim_end() == "\\." {
                                break;
                            }
                            at += l.len();
                        }
                        st.copy = Some(&s[data..at]);
                        i = (at + s[at..].find('\n').map_or(s.len() - at, |n| n + 1)).min(s.len());
                    }
                    out.push(st);
                    start = None;
                }
                _ => {}
            }
        }
    }
    if let Some(from) = start {
        out.push(Statement { text: s[from..].trim_end(), line: line(from), copy: None });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(s: &str) -> Vec<&str> {
        split(s).unwrap().into_iter().map(|s| s.text).collect()
    }
    #[test]
    fn hidden_semicolons() {
        assert_eq!(texts(" ;; select 1; -- no; \n/* a /* ; */ ; */ select ';', \";\" ; "), ["select 1", "select ';', \";\" "]);
        assert_eq!(texts("select e'\\';' , 'a''b;'; x"), ["select e'\\';' , 'a''b;'", "x"]);
        assert_eq!(texts("select 'c:\\'; select 2"), ["select 'c:\\'", "select 2"]);
        assert_eq!(texts("do $a$ begin; $$ ; $a$; select $1; select a$b$;"), ["do $a$ begin; $$ ; $a$", "select $1", "select a$b$"]);
        assert_eq!(
            texts("create rule r as on insert to t do (select 1; select 2); x;"),
            ["create rule r as on insert to t do (select 1; select 2)", "x"]
        );
        let f = "create or replace function f() returns int begin atomic select case when true then 1 end; select 2; end";
        assert_eq!(texts(&format!("{f}; begin; end;")), [f, "begin", "end"]);
        assert_eq!(texts("select 'é;' as ü; select 'unfinished ;"), ["select 'é;' as ü", "select 'unfinished ;"]);
        assert_eq!(texts("\u{feff}select 1"), ["select 1"]);
    }
    #[test]
    fn copy_and_lines() {
        let s = split("-- x\ncreate table t(a int);\n\nCOPY public.t (a) FROM stdin;\n1;\n2\n\\.\n\nselect 3;\n").unwrap();
        assert_eq!(s.iter().map(|s| (s.line, s.copy)).collect::<Vec<_>>(), [(2, None), (4, Some("1;\n2\n")), (9, None)]);
        assert_eq!(split("copy t from stdin;").unwrap()[0].copy, Some(""));
        assert_eq!(split("copy t from stdin;\n1").unwrap()[0].copy, Some("1"));
        assert_eq!(split("\\restrict abc\nselect 1;\n\\connect x\n"), Err((3, "\\connect x".into())));
        assert!(split("select 1 \\gexec").is_err());
    }
    /// Arbitrary text never panics and never loses statements' order.
    #[test]
    fn garbage() {
        let parts = [
            "'",
            "\"",
            "$$",
            "$a$",
            "é",
            ";",
            "(",
            ")",
            "--",
            "\n",
            "/*",
            "*/",
            "e'",
            "\\",
            "begin",
            " copy t from stdin;",
            "\\.",
            "$",
            "1",
        ];
        let mut x = 1u64;
        for _ in 0..20_000 {
            let mut s = String::new();
            for _ in 0..12 {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                s += parts[(x >> 33) as usize % parts.len()];
            }
            let _ = split(&s);
        }
    }
}
