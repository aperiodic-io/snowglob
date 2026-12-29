//! What the sessions in a store take of it, in MiB: used DIR/store FORMAT      Its server must have ended. For arch/install/stores.py.
fn main() -> std::io::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let t = snowglob_storage::tree::Tree::open(a[1].as_ref(), &a[2])?;
    println!("{}", t.usage().0 >> 20);
    Ok(())
}
