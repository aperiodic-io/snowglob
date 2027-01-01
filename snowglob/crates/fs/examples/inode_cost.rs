use snowglob_fs::{Cred, Fs};
fn anon() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines().find_map(|l| l.strip_prefix("RssAnon:")).unwrap().split_whitespace().next().unwrap().parse().unwrap()
}
fn main() {
    let c = Cred::root();
    for (long, per) in [(0usize, 100u32), (0, 1), (200, 100)] {
        let mut fs = Fs::new();
        let (n, a) = (200_000u32, anon());
        let mut d = 1;
        for i in 0..n / per {
            d = fs.mkdir(1, format!("d{i}").as_bytes(), 0o755, &c).unwrap();
            for k in 1..per {
                fs.create(d, format!("f{k}{}", "x".repeat(long)).as_bytes(), 0o644, &c).unwrap();
            }
        }
        std::mem::forget(unsafe { snowglob_flake::at_rest(|| fs.clone()) });
        println!("names of {} bytes, {per} in a directory: {} bytes of memory each ({d})", long + 3, (anon() - a) * 1024 / n as u64);
    }
}
