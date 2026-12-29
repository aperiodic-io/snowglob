//! Load from outside a running server. One JSON line per run; every answer is checked.
//!
//!   load http ADDR KEY PATH BODY RATE SECONDS THREADS     POST at RATE per second; BODY must print `hi`
//!   load pg ADDR connect|open RATE SECONDS THREADS        `SELECT 1`, on a new connection each time or on kept ones
//!   load storm connect|open WAIT_S ADDR...                one `SELECT 1` to every address at the same moment;
//!                                                         `open` connects first and lets the machines fall asleep for WAIT_S
//!
//! Requests arrive at random (Poisson) times fixed in advance, whether or not earlier ones were
//! answered, and latency counts from that time. A server that stalls is therefore charged for
//! every request that should have been sent meanwhile (no coordinated omission). `late` says how far
//! behind the schedule requests were sent: if that is large, THREADS were all waiting.
use snowglob_base_server::run::Client;
use snowglob_base_server::util::J;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Pg(TcpStream);
impl Pg {
    fn connect(addr: &str) -> R<Pg> {
        let s = TcpStream::connect(addr).map_err(err)?;
        s.set_nodelay(true).map_err(err)?;
        s.set_read_timeout(Some(Duration::from_secs(60))).map_err(err)?;
        let mut p = Pg(s);
        let mut b = vec![0, 0, 0, 0, 0, 3, 0, 0];
        b.extend(b"user\0postgres\0database\0postgres\0\0");
        let n = b.len() as u32;
        b[..4].copy_from_slice(&n.to_be_bytes());
        p.0.write_all(&b).map_err(err)?;
        p.ready()?;
        Ok(p)
    }
    /// Everything up to ReadyForQuery.
    fn ready(&mut self) -> R<Vec<u8>> {
        let mut b = vec![];
        let mut chunk = [0; 8192];
        loop {
            let n = self.0.read(&mut chunk).map_err(err)?;
            if n == 0 {
                return Err(format!("closed: {}", String::from_utf8_lossy(&b)));
            }
            b.extend(&chunk[..n]);
            let mut at = 0;
            while b.len() >= at + 5 {
                let len = u32::from_be_bytes(b[at + 1..at + 5].try_into().unwrap()) as usize + 1;
                if b.len() < at + len {
                    break;
                }
                match b[at] {
                    b'E' => return Err(String::from_utf8_lossy(&b[at + 5..at + len]).replace('\0', " ")),
                    b'Z' => return Ok(b),
                    _ => at += len,
                }
            }
        }
    }
    fn select(&mut self) -> R<()> {
        self.0.write_all(b"Q\0\0\0\x0dSELECT 1\0").map_err(err)?;
        let r = self.ready()?;
        // DataRow with one column of one byte.
        if r.windows(12).any(|w| w == b"D\0\0\0\x0c\0\x01\0\0\0\x011") {
            Ok(())
        } else {
            Err("wrong answer".into())
        }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn quantiles(mut v: Vec<u64>) -> String {
    v.sort_unstable();
    let q = |q: f64| v.get(((v.len() as f64 * q) as usize).min(v.len().saturating_sub(1))).map_or(0.0, |x| *x as f64 / 1e3);
    format!("{{\"min\":{:.1},\"p50\":{:.1},\"p95\":{:.1},\"p99\":{:.1},\"max\":{:.1}}}", q(0.0), q(0.5), q(0.95), q(0.99), q(1.0))
}
fn quote(s: &str) -> String {
    format!("\"{}\"", s.chars().filter(|c| !c.is_control()).take(200).collect::<String>().replace(['\\', '"'], "'"))
}

/// Run `op` at `rate` for `secs`; `make` prepares each thread.
fn open_loop<S>(rate: f64, secs: f64, threads: usize, make: impl Fn() -> R<S> + Sync, op: impl Fn(&mut S) -> R<()> + Sync) {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut due = vec![];
    let mut t = 0.0;
    while t < secs {
        t -= (1.0 - rng.next()).ln() / rate;
        due.push(Duration::from_secs_f64(t));
    }
    // SAFETY: a plain prctl; threads started below inherit the setting. Sleeps end 50 us late otherwise.
    unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, 1) };
    let (next, ready) = (AtomicUsize::new(0), Barrier::new(threads + 1));
    let (lat, late, errors) = (Mutex::new(vec![]), Mutex::new(vec![]), Mutex::new(vec![]));
    let start = Mutex::new(Instant::now());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut st = make();
                ready.wait();
                ready.wait();
                let start = *start.lock().unwrap();
                let (mut a, mut b, mut e) = (vec![], vec![], vec![]);
                loop {
                    let i = next.fetch_add(1, Relaxed);
                    let Some(&d) = due.get(i) else { break };
                    if let Some(w) = d.checked_sub(start.elapsed()) {
                        std::thread::sleep(w);
                    }
                    b.push((start.elapsed() - d).as_nanos() as u64);
                    match st.as_mut().map_err(|e| e.clone()).and_then(&op) {
                        Ok(()) => a.push((start.elapsed() - d).as_nanos() as u64),
                        Err(x) => {
                            e.push(x);
                            st = make();
                        }
                    }
                }
                lat.lock().unwrap().extend(a);
                late.lock().unwrap().extend(b);
                errors.lock().unwrap().extend(e);
            });
        }
        ready.wait();
        *start.lock().unwrap() = Instant::now() + Duration::from_millis(50);
        ready.wait();
    });
    let wall = start.lock().unwrap().elapsed();
    let (lat, late, errors) = (lat.into_inner().unwrap(), late.into_inner().unwrap(), errors.into_inner().unwrap());
    println!(
        "{{\"rate\":{rate},\"seconds\":{:.1},\"sent\":{},\"ok\":{},\"errors\":{},\"error\":{},\"per_s\":{:.0},\"latency_us\":{},\"late_us\":{}}}",
        wall.as_secs_f64(),
        due.len(),
        lat.len(),
        errors.len(),
        quote(errors.first().map_or("", |e| e)),
        lat.len() as f64 / wall.as_secs_f64(),
        quantiles(lat),
        quantiles(late)
    );
}

fn storm(open: bool, wait: f64, addrs: &[String]) {
    let gate = Arc::new(Barrier::new(addrs.len() + 1));
    let ts: Vec<_> = addrs
        .iter()
        .map(|a| {
            let (a, gate) = (a.clone(), gate.clone());
            let run = move || -> R<(Instant, Instant)> {
                let kept = if open { Some(Pg::connect(&a).and_then(|mut p| p.select().map(|_| p))) } else { None };
                gate.wait();
                gate.wait();
                let t = Instant::now();
                match kept {
                    Some(p) => p?.select()?,
                    None => Pg::connect(&a)?.select()?,
                }
                Ok((t, Instant::now()))
            };
            std::thread::Builder::new().stack_size(128 << 10).spawn(run).unwrap()
        })
        .collect();
    gate.wait();
    std::thread::sleep(Duration::from_secs_f64(wait));
    // The clock of all of them starts here, because all of them want their answer from now on.
    let t0 = Instant::now();
    gate.wait();
    let r: Vec<_> = ts.into_iter().map(|t| t.join().unwrap()).collect();
    let errors: Vec<&String> = r.iter().filter_map(|r| r.as_ref().err()).collect();
    let ok: Vec<_> = r.iter().flatten().collect();
    println!(
        "{{\"machines\":{},\"ok\":{},\"errors\":{},\"error\":{},\"latency_us\":{},\"own_us\":{}}}",
        addrs.len(),
        ok.len(),
        errors.len(),
        quote(errors.first().map_or("", |e| e)),
        quantiles(ok.iter().map(|r| (r.1 - t0).as_nanos() as u64).collect()),
        quantiles(ok.iter().map(|r| (r.1 - r.0).as_nanos() as u64).collect())
    );
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| a[i].parse::<f64>().unwrap_or_else(|_| panic!("bad number {}", a[i]));
    match a.first().map(|s| &s[..]) {
        Some("http") => open_loop(
            num(5),
            num(6),
            num(7) as usize,
            || Client::new(&a[1], &a[2]).map_err(err),
            |c| {
                let (st, b) = c.call("POST", &a[3], a[4].as_bytes()).map_err(err)?;
                let j = J::parse(&b).map_err(err)?;
                if (st, j.get("result").get("output").str()) == (200, Some("hi\n")) {
                    Ok(())
                } else {
                    Err(format!("{st}: {j}"))
                }
            },
        ),
        Some("pg") if a[2] == "open" => open_loop(num(3), num(4), num(5) as usize, || Pg::connect(&a[1]), |p| p.select()),
        Some("pg") => open_loop(num(3), num(4), num(5) as usize, || Ok(()), |_| Pg::connect(&a[1])?.select()),
        Some("storm") => storm(a[1] == "open", num(2), &a[3..]),
        _ => panic!("see the top of examples/load.rs"),
    }
}
