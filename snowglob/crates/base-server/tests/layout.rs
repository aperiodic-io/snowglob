//! When does the name of the stored layout change? See ../layout.rs.
#[path = "../layout.rs"]
mod layout;
use layout::*;

#[test]
fn it_sees_all_of_a_machine() {
    let l = layout(&sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")));
    for what in [
        "next_port:u16",
        "Fd{file:u32,cloexec:bool}",
        "Vma{start:u64",
        "MsgQ{perm:Perm",
        "fn put_inode(",
        "fn encode_page_map(",
        "const MAGIC:u64=",
    ] {
        assert!(l.contains(what), "{what} is missing in\n{l}");
    }
}

/// What is stored now has the name that layout.rs writes down, so that no change renames the stored sessions without anybody noticing:
/// #304 wrote a variable of a writer with another name, and the next version refused every session stored before it.
#[test]
fn the_layout_has_the_name_written_down() {
    let l = layout(&sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")));
    assert_eq!(
        name(&l),
        NAME,
        "the stored layout has the hash {:#018x}, which gives no name but its own: if the bytes that are written are the same, add it to \
         SAME in layout.rs once tests/upgrade.py passes; if what is stored changed, set NAME",
        hash(&l)
    );
    // The control: the same kind of change as in #304, another name for the variable of a writer, gives another name, which the
    // assertion above refuses.
    let mut s = sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    let f = s.iter_mut().find(|f| f.0.ends_with("base-server/src/keep.rs")).unwrap();
    let old = "    let mut e = Enc(vec![rec::IMAGE]);\n    e.u(cell.sid).u(0);\n    e\n";
    assert_eq!(f.1.matches(old).count(), 1);
    f.1 = f.1.replace(old, "    let mut w = Enc(vec![rec::IMAGE]);\n    w.u(cell.sid).u(0);\n    w\n");
    assert_ne!(name(&layout(&s)), NAME, "another name of a variable in a writer went unnoticed");
}

fn with(file: &str, old: &str, new: &str) -> u64 {
    let mut l = sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    let f = l.iter_mut().find(|f| f.0.ends_with(file)).unwrap();
    assert_eq!(f.1.matches(old).count(), 1, "{file}: {old}");
    f.1 = f.1.replace(old, new);
    hash(&layout(&l))
}

#[test]
fn it_changes_with_what_is_stored_and_with_nothing_else() {
    let now = hash(&layout(&sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))));
    for (file, old, new) in [
        // A comment, another way to break lines, a stricter reader, a field that is not stored.
        ("crystal/src/state.rs", "pub struct Fd {", "/// Mine; and \"yours\".\npub struct Fd {"),
        ("crystal/src/state.rs", "codec!(struct Fd { file, cloexec });", "codec!(struct Fd {\n    file, // where\n    cloexec,\n});"),
        ("flurry/src/wire.rs", "        x[0] = 0;\n", "        x[0] = 0;\n        if pc == 7 { return None }\n"),
        ("flurry/src/mm.rs", "    code_space: u64,\n", "    code_space: u64,\n    pub more: u64,\n"),
        ("crystal/src/kern.rs", "    pub(crate) freed: u64,\n", "    pub(crate) freed: u64,\n    pub(crate) more: u64,\n"),
        // How the store keeps it: a stricter reader, and how it is held in memory.
        ("storage/src/tree.rs", "(blocks > 0 && crc32c", "(blocks > 1 && crc32c"),
        ("storage/src/tree.rs", "const REACH: u64 = 64 << 20;", "const REACH: u64 = 32 << 20;"),
        // Beside a writer, and in a test of one.
        ("base-server/src/hub.rs", "if g.len() >= self.cfg.max_sessions {", "if g.len() > self.cfg.max_sessions {"),
        ("base-server/src/outbound.rs", "texts: vec![\"{}\".into(), ", "texts: vec!["),
        ("net/src/proto.rs", "fn encode(&self, out: &mut Vec<u8>);", "fn encode(&self, out: &mut Vec<u8>, more: u8);"),
    ] {
        assert_eq!(with(file, old, new), now, "{new}");
    }
    for (file, old, new) in [
        // Another order, another type, one more, another writer, the numbers.
        ("crystal/src/sysv.rs", "codec!(struct Perm { ns, key,", "codec!(struct Perm { key, ns,"),
        ("crystal/src/state.rs", "    pub cloexec: bool,", "    pub cloexec: u8,"),
        ("crystal/src/kern.rs", "    pub(crate) next_port: u16,", "    pub(crate) next_port: Option<u16>,"),
        ("crystal/src/codec.rs", "            proc_ino,\n            boot_id,\n", "            boot_id,\n            proc_ino,\n"),
        ("crystal/src/state.rs", "    PipeR(u32),", "    PipeR(Vec<u32>),"),
        (
            "flurry/src/mm.rs",
            "        (self.brk0, self.brk, self.filtered).enc(w);\n",
            "        (self.brk, self.brk0, self.filtered).enc(w);\n",
        ),
        ("crystal/src/codec.rs", "    free.enc(&mut w);\n", ""),
        ("fs/src/codec.rs", "const VERSION: u8 = 2;", "const VERSION: u8 = 3;"),
        ("fs/src/codec.rs", "    put(out, zigzag(s.mtime));\n", ""),
        ("base-server/src/session.rs", "e.u(self.cpu_s).u(self.idle_s)", "e.u(self.idle_s).u(self.cpu_s)"),
        // What a session may reach, and the names it has asked for.
        ("base-server/src/outbound.rs", "e.u(a.files.is_some() as u64).s(a.files().unwrap_or(\"\"));", "e.s(a.files().unwrap_or(\"\"));"),
        ("net/src/dns.rs", "[n.as_str().as_bytes(), b\"\\n\"].concat()", "[n.as_str().as_bytes(), b\"\\0\"].concat()"),
        // A template, the head of a stored machine in both stores, a record of the log, the numbers of the records, how a number is written.
        ("base-server/src/tmpl.rs", "e.u(uid as u64).u(gid as u64)", "e.u(gid as u64).u(uid as u64)"),
        (
            "base-server/src/stored.rs",
            "e.s(&cell.name).u(cell.template.id).u(cell.created_ns);",
            "e.s(&cell.name).u(cell.created_ns).u(cell.template.id);",
        ),
        ("base-server/src/keep.rs", "e.s(state()).u(lsn).s(&cell.name)", "e.s(state()).s(&cell.name).u(lsn)"),
        ("base-server/src/hub.rs", ".b(&seed).pairs(env).u(unix_ns());", ".pairs(env).b(&seed).u(unix_ns());"),
        (
            "storage/src/wal.rs",
            "            v >>= 7;\n        }\n        self.0.push",
            "            v >>= 6;\n        }\n        self.0.push",
        ),
        // The records, batches and first blocks of the store that holds it all, and the numbers in them.
        (
            "storage/src/tree.rs",
            "for v in [id, parent, pages.len() as u64, meta.len() as u64] {",
            "for v in [parent, id, pages.len() as u64, meta.len() as u64] {",
        ),
        ("storage/src/tree.rs", "    o.extend_from_slice(&a.to_le_bytes());\n", "    o.extend_from_slice(&a.to_be_bytes());\n"),
        ("storage/src/tree.rs", "    let c = crc32c(crc32c(0, &b), recs);\n", "    let c = crc32c(0, recs);\n"),
        ("storage/src/tree.rs", "for v in [n.seq, n.gen, n.nonce,", "for v in [n.gen, n.seq, n.nonce,"),
        ("storage/src/tree.rs", "const GEN: u8 = 5;", "const GEN: u8 = 6;"),
        ("storage/src/tree.rs", ".zip([n.gen, n.nonce, n.at, n.mark])", ".zip([n.nonce, n.gen, n.at, n.mark])"),
        // A long description in parts.
        ("base-server/src/parts.rs", "e.s(name).u(d.len() as u64)", "e.u(d.len() as u64).s(name)"),
        ("storage/src/tree.rs", "drop=3: machine 0;", "drop=3: 0 machine;"),
        ("storage/src/tree.rs", "const GONE: u64 = u64::MAX - 1;", "const GONE: u64 = u64::MAX - 2;"),
    ] {
        assert_ne!(with(file, old, new), now, "{new}");
    }
}

/// Nobody has to remember a list: a writer in a new file counts, and so does a record of the log written in the middle of something.
#[test]
fn a_new_writer_counts() {
    let l = sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    let more = |name: &str, text: &str| {
        let new = (format!("/x/{name}"), text.to_string());
        hash(&layout(&[&l[..], &[new]].concat())) != hash(&layout(&l))
    };
    assert!(more("net/src/new.rs", "impl Later { pub fn encode(&self) -> Vec<u8> { vec![] } }"));
    // One that the search could not follow is refused.
    assert!(std::panic::catch_unwind(|| more("base-server/src/new.rs", "fn f() { let (mut e, n) = (Enc(vec![1]), 0); e.u(n); }")).is_err());
    // Neither a `;` inside of brackets nor a text ends it.
    let hashes = ["1", "2"].map(|n| {
        let new = ("/x/net/src/new.rs".into(), format!("fn encode(k: &[u8; 4]) {{ put({n}); }}"));
        hash(&layout(&[&l[..], &[new]].concat()))
    });
    assert_ne!(hashes[0], hashes[1]);
    assert!(more("base-server/src/new.rs", "fn f() { log(&Enc(vec![rec::DELETE]).u(7).0); }"));
    assert!(more("base-server/src/new.rs", "fn f() { let mut e = Enc::default(); if x { e.u(7); } }"));
    assert!(!more("base-server/src/new.rs", "fn f() { g(7); } #[cfg(test)] mod tests { fn f() { Enc::default().u(7); } }"));
}
