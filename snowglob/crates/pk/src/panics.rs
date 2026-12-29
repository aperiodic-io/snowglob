//! `pk panics ROOT`: a panic under the lock of a machine ends the process at once. `PK_NOGUARD=1`, the control: the lock is held for ever.
use crate::*;
pub fn main(root: &str) {
    if std::env::var_os("PK_PANICS").is_some() {
        let (s, _t) = smp(image(root), 2);
        let s2 = s.clone();
        let _ = std::thread::spawn(move || s2.with(|_, _| -> () { panic!("on purpose, under the lock") })).join();
        s.with(|_, _| ());
        std::process::exit(0);
    }
    let mut c = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["panics", root])
        .env("PK_PANICS", "1")
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let t = Instant::now();
    let end = loop {
        match c.try_wait().unwrap() {
            Some(s) => break Some(s),
            None if t.elapsed().as_secs() >= 20 => break None,
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    };
    let signal = end.and_then(|s| std::os::unix::process::ExitStatusExt::signal(&s));
    if end.is_none() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let ok = signal == Some(libc::SIGABRT);
    println!(
        "{} panic under the lock: {}",
        if ok { "ok" } else { "WRONG" },
        if end.is_none() { "still there after 20 s".into() } else { format!("ended by {signal:?} after {} ms", t.elapsed().as_millis()) }
    );
    std::process::exit(!ok as i32);
}
