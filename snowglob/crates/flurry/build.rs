//! The numbers that the native engine and the program of its confined processes share: snowglob-dome' stub/abi.h, as Rust.
fn main() {
    let abi = std::env::var("CARGO_MANIFEST_DIR").unwrap() + "/../dome/stub/abi.h";
    println!("cargo:rerun-if-changed={abi}");
    if std::env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap();
    // Both sides use the same numbers.
    let mut rs = String::new();
    for l in std::fs::read_to_string(abi).unwrap().lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        if let ["#define", name, n] = w[..] {
            if n.starts_with(|c: char| c.is_ascii_digit()) {
                rs += &format!("pub const {name}: u64 = {n};\n");
            }
        }
    }
    std::fs::write(out + "/abi.rs", rs).unwrap();
}
