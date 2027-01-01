//! handed ROOT CPUS ROUNDS: frames go from one machine to another and back while a process of each that has them mapped sleeps
//! (guest/handed.c). Machine A writes a file, its sleeper reads it, and A gives the frames back. B gets the same ones for its file, its
//! sleeper writes them through its mapping, and B gives them back in turn, while that sleeper's confined process still has its right to
//! write. Then they come back to the same pages of A. Each sleeper must lose what its machine gave up before it runs again: A's finds what
//! A wrote, also after B's has written once more. The contents say so, without the book. Control: PK_KEEPSTALE=1.
use crate::*;

const PAGES: u64 = 16;
struct One(Arc<Smp>, Vec<std::thread::JoinHandle<()>>, snowglob_crystal::Pid);
impl One {
    /// One line for the guest, and how many pages it found wrong. One that doesn't answer has found none of them right.
    fn tell(&self, line: String) -> u32 {
        self.0.with(|m, _| m.write_stdin(self.2, format!("{line}\n").as_bytes()));
        let mut got = vec![];
        self.0.drive_for(5_000_000_000, |_, e| {
            if let Event::Output { data, .. } = e {
                got.extend_from_slice(data);
            }
            got.ends_with(b"\n")
        });
        let said = String::from_utf8_lossy(&got);
        said.trim().parse().unwrap_or_else(|_| {
            println!("  no answer to {line}: {said:?}");
            PAGES as u32
        })
    }
    /// The frames of its file.
    fn frames(&self) -> Vec<Option<u32>> {
        self.0.with(|m, _| {
            let ino = m.fs().resolve(snowglob_fs::ROOT, b"/tmp/handed", true, &snowglob_fs::Cred::root()).unwrap();
            (0..PAGES).map(|p| m.fs().map_of(ino).and_then(|m| m.get(p)).map(|f| f.index())).collect()
        })
    }
}
/// A machine in which the guest waits for its first line.
fn one(m: Machine, n: usize) -> One {
    let (s, t) = smp(m, n);
    watch(&s, 60);
    let pid = s.with(|m, _| m.spawn(Spawn { stdin: Io::Pipe, ..spec(&["handed".into()], 0) })).unwrap();
    One(s, t, pid)
}
/// copied ROOT CPUS ROUNDS: machine A rests and has given its confined processes back; B starts, and a process of it may write 16 pages. Then A
/// is copied: nothing of B changes, and the book must not count that as a copy of B, which may have the place in memory that A's processes had.
/// Then B is copied and writes on: the copy must not see it. Control: PK_NOSHARE=1, a copy leaves the original its right to write.
pub fn copied(a: &[String]) {
    let (n, rounds): (usize, u32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    let root = image(&a[0]);
    // SAFETY: `root` is an image that no CPU has.
    let x = one(unsafe { twin(&root) }, n);
    let (mut bad, mut seen) = (0, 0);
    for i in 0..rounds {
        let v = i * 8 + 1;
        x.tell(format!("w {v}"));
        bad += x.tell(format!("s {v} 0"));
        while !x.0.rest() {
            std::thread::sleep(Duration::from_micros(200));
        }
        // SAFETY: as above.
        let y = one(unsafe { twin(&root) }, n);
        y.tell(format!("w {}", v + 1));
        bad += y.tell(format!("s {} {}", v + 1, v + 2));
        let copy = |s: &Smp| {
            s.freeze();
            let m = s.with(|m, _| m.clone());
            s.thaw();
            m
        };
        drop(copy(&x.0));
        bad += y.tell(format!("s {} {}", v + 2, v + 3));
        let (s, t) = smp(copy(&y.0), n);
        watch(&s, 60);
        let z = One(s, t, y.2);
        bad += y.tell(format!("s {} {}", v + 3, v + 4));
        seen += z.tell(format!("s {} 0", v + 3));
        for One(s, t, _) in [y, z] {
            s.finish(t);
        }
    }
    x.0.finish(x.1);
    crate::book();
    let what = if bad + seen > 0 { "WRONG" } else { "ok" };
    println!("{what} copied: {rounds} rounds, {bad} pages not right, {seen} pages of a copy written by its original");
    std::process::exit((what != "ok") as i32);
}
pub fn main(a: &[String]) {
    let (n, rounds): (usize, u32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    let root = image(&a[0]);
    // SAFETY: `root` is an image that no CPU has.
    let (x, y) = (one(unsafe { twin(&root) }, n), one(root, n));
    // Pages that had the same frame in A, then in B, then in A again; those that a sleeper found wrong; those of A that B has written.
    let (mut came, mut bad, mut theirs) = (0, 0, 0);
    for i in 0..rounds {
        let v = i * 8 + 1;
        x.tell(format!("w {v}"));
        bad += x.tell(format!("s {v} 0"));
        let first = x.frames();
        x.tell("p".into());
        y.tell(format!("w {}", v + 1));
        // Before its sleeper writes: `Machine::fs` takes back every right to write, and the one that B's sleeper keeps is the point.
        let between = y.frames();
        bad += y.tell(format!("s {} {}", v + 1, v + 2));
        y.tell("p".into());
        x.tell(format!("w {}", v + 3));
        came += x.frames().iter().zip(&first).zip(&between).filter(|((a, b), c)| a.is_some() && a == b && a == c).count();
        bad += x.tell(format!("s {} 0", v + 3));
        y.tell(format!("w {}", v + 4));
        bad += y.tell(format!("s {} {}", v + 4, v + 5));
        theirs += x.tell(format!("s {} 0", v + 3));
        y.tell("p".into());
        x.tell("p".into());
    }
    for One(s, t, _) in [x, y] {
        s.finish(t);
    }
    crate::book();
    // Frames that went elsewhere show nothing.
    let few = came < rounds as usize;
    let what = if bad + theirs > 0 {
        "WRONG"
    } else if few {
        "not enough samples:"
    } else {
        "ok"
    };
    println!("{what} handed: {rounds} rounds, {came} pages came back to their frame from another machine, {bad} pages not right, {theirs} written by the other one");
    std::process::exit((what != "ok") as i32);
}
