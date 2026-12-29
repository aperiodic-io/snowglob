//! Embeds the web console: every servable file under snowglob/console except dev/.
mod layout;
use std::fmt::Write;
use std::path::{Path, PathBuf};

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    let Ok(l) = std::fs::read_dir(d) else { return };
    for p in l.flatten().map(|e| e.path()) {
        if p.is_dir() && !p.ends_with("dev") {
            walk(&p, out);
        } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| mime(e).is_some()) {
            out.push(p);
        }
    }
}
fn mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "png" => "image/png",
        _ => return None,
    })
}
/// FNV-1a over all Rust files below the given paths. Not a defence, only a change detector.
fn fingerprint(paths: &[&str]) -> u64 {
    fn add(p: &Path, h: &mut u64) {
        if p.is_dir() {
            let mut l: Vec<_> = std::fs::read_dir(p).unwrap().flatten().map(|e| e.path()).collect();
            l.sort();
            return l.iter().for_each(|p| add(p, h));
        }
        for b in std::fs::read(p).unwrap() {
            *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    let mut h = 0xcbf2_9ce4_8422_2325;
    for p in paths {
        let p = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("..").join(p);
        println!("cargo:rerun-if-changed={}", p.display());
        add(&p, &mut h);
    }
    h
}

fn main() {
    // Everything that decides what a guest does and how its instructions are counted.
    let engine = fingerprint(&["flake/src", "flurry/src", "dome/stub", "fs/src", "crystal/src"]);
    // The engines for RISC-V programs, gone since December 2026, wrote other machines, whose names didn't have this word.
    let kind = "native-";
    println!("cargo:rustc-env=SNOWGLOB_ENGINE_ID={kind}{engine:016x}");
    // How a machine is written to disk.
    println!("cargo:rerun-if-changed=layout.rs");
    layout::SOURCES.iter().for_each(|d| println!("cargo:rerun-if-changed=../{d}"));
    let crates = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("..");
    let state = layout::name(&layout::layout(&layout::sources(&crates)));
    println!("cargo:rustc-env=SNOWGLOB_STATE_ID={kind}{state:016x}");
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../console");
    println!("cargo:rerun-if-changed={}", root.display());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut s = String::from("pub static FILES: &[(&str, &str, &[u8])] = &[\n");
    for f in files {
        println!("cargo:rerun-if-changed={}", f.display());
        let name = f.strip_prefix(&root).unwrap().to_str().unwrap();
        let t = mime(f.extension().unwrap().to_str().unwrap()).unwrap();
        // Included by a path relative to console.rs: an absolute one would end up in the crate and make
        // the binary depend on the build directory.
        let copy = format!("console-{}", name.replace('/', "-"));
        std::fs::copy(&f, out.join(&copy)).unwrap();
        writeln!(s, "    ({name:?}, {t:?}, include_bytes!({copy:?})),").unwrap();
    }
    s.push_str("];\n");
    std::fs::write(out.join("console.rs"), s).unwrap();
}
