//! The names of all switches (`PK_...`, `NK_...`) that the kernel or pk reads, from the sources: src/main.rs refuses any other.
//! One that got lost would make a control or a test that proves nothing. So would one that only a build with the feature `hostile` reads
//! (`snowglob_flake::switch`: all those of the kernel's crates), given to another build: that is refused, too.
use std::{collections::BTreeSet, fs, path::Path};

fn look(dir: &Path, all: &mut BTreeSet<String>) {
    for e in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        if e.is_dir() {
            look(&e, all);
        } else if e.extension().is_some_and(|x| x == "rs") {
            for s in fs::read_to_string(&e).unwrap().split('"') {
                if (s.starts_with("PK_") || s.starts_with("NK_"))
                    && s.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
                {
                    all.insert(s.into());
                }
            }
        }
    }
}
fn main() {
    let names = |crates: &[&str]| {
        let mut all = BTreeSet::new();
        for c in crates {
            let d = Path::new("..").join(c).join("src");
            println!("cargo:rerun-if-changed={}", d.display());
            look(&d, &mut all);
        }
        format!("{all:?}").replace('{', "[").replace('}', "]")
    };
    // (those of the kernel, those of pk itself)
    let both = format!("(&{}, &{})", names(&["flake", "flurry", "fs", "crystal"]), names(&["pk"]));
    fs::write(std::env::var("OUT_DIR").unwrap() + "/switches.rs", both).unwrap();
}
