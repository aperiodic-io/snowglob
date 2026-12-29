//! Fingerprint of everything that decides what a build produces. It is part of every cache key, so
//! that a changed engine, unpacker or builder starts from nothing.
use std::path::Path;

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

fn main() {
    let mut h = 0xcbf2_9ce4_8422_2325;
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    for p in ["flake/src", "flurry/src", "fs/src", "crystal/src", "mold/src", "scene/src"] {
        let p = Path::new(&root).join("..").join(p);
        println!("cargo:rerun-if-changed={}", p.display());
        add(&p, &mut h);
    }
    println!("cargo:rustc-env=SNOWGLOB_TEMPLATE_ENGINE={h:016x}");
}
