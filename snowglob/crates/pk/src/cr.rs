//! Headless Chromium in a machine with several CPUs: `pk cr ROOT CPUS`, ROOT from arch/chromium/native/root.sh. The steps and flags of
//! arch/chromium/native/baseline.py, then forks of the loaded browser. DevTools goes over the machine's stdin and stdout.
use crate::*;

const PAGE: &str = "\"url\":\"file:///root/page.html\"";
const WORK: [(&str, &str); 3] = [
    ("cpu loop", "(()=>{let s=0;for(let i=0;i<3e7;i++)s+=i%7;return s})()"),
    ("dom", "(()=>{for(let i=0;i<4000;i++){const d=document.createElement('div');d.textContent=i;document.body.append(d);if(i%50==0)d.offsetWidth}return 1})()"),
    ("objects", "(()=>{let a=[];for(let i=0;i<2e5;i++)a.push({i,s:'x'+i});return JSON.parse(JSON.stringify(a)).length})()"),
];
#[derive(Clone)]
struct Tab {
    pid: u32,
    n: u64,
    buf: Vec<u8>,
    got: Vec<String>,
    sid: String,
}
fn field<'a>(s: &'a str, k: &str) -> &'a str {
    s.split_once(&format!("\"{k}\":\"")).map_or("", |x| x.1.split('"').next().unwrap())
}
impl Tab {
    fn until(&mut self, s: &Smp, f: impl Fn(&str) -> bool) -> String {
        loop {
            if let Some(i) = self.got.iter().position(|g| f(g)) {
                return self.got.remove(i);
            }
            let (pid, buf) = (self.pid, &mut self.buf);
            let ok = s.drive(|_, e| match e {
                Event::Output { pid: p, data, .. } if *p == pid => {
                    buf.extend_from_slice(data);
                    data.contains(&0)
                }
                Event::Exit { pid: p, status, .. } if *p == pid => panic!("the browser ended: {status}"),
                _ => false,
            });
            assert!(ok, "no answer\n{}", s.show());
            while let Some(i) = self.buf.iter().position(|&b| b == 0) {
                self.got.push(String::from_utf8_lossy(&self.buf[..i]).into_owned());
                self.buf.drain(..=i);
            }
        }
    }
    fn call(&mut self, s: &Smp, method: &str, params: &str) -> String {
        self.n += 1;
        let sid =
            if self.sid.is_empty() || method.starts_with("Target.") { String::new() } else { format!(",\"sessionId\":\"{}\"", self.sid) };
        let b = format!("{{\"id\":{},\"method\":\"{method}\",\"params\":{{{params}}}{sid}}}\0", self.n).into_bytes();
        let mut at = 0;
        while at < b.len() {
            at += s.with(|m, _| m.write_stdin(self.pid, &b[at..]));
        }
        let id = format!("{{\"id\":{},", self.n);
        let r = self.until(s, |g| g.starts_with(&id));
        assert!(!r.contains("\"error\":{"), "{method}: {r}");
        r
    }
    fn eval(&mut self, s: &Smp, e: &str) -> String {
        let r = self.call(
            s,
            "Runtime.evaluate",
            &format!("\"returnByValue\":true,\"awaitPromise\":true,\"expression\":\"{}\"", e.replace('"', "\\\"")),
        );
        r.split_once("\"value\":").map_or(r.clone(), |x| x.1.split('}').next().unwrap().trim_matches('"').into())
    }
    fn go(&mut self, s: &Smp) {
        self.got.clear();
        self.call(s, "Page.navigate", PAGE);
        self.until(s, |g| g.contains("\"Page.loadEventFired\""));
    }
    fn shot(&mut self, s: &Smp) -> String {
        field(&self.call(s, "Page.captureScreenshot", "\"format\":\"png\",\"optimizeForSpeed\":true"), "data").into()
    }
    fn open(&mut self, s: &Smp) {
        self.sid.clear();
        let t = self.call(s, "Target.createTarget", "\"url\":\"about:blank\"");
        let a = self.call(s, "Target.attachToTarget", &format!("\"flatten\":true,\"targetId\":\"{}\"", field(&t, "targetId")));
        self.sid = field(&a, "sessionId").into();
        self.call(s, "Page.enable", "");
    }
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}
fn each(what: &str, n: usize, f: impl FnMut()) {
    each_of(None, what, n, f)
}
/// With the counters of a machine, per round.
fn each_of(s: Option<&Smp>, what: &str, n: usize, mut f: impl FnMut()) {
    let old = s.map(stats);
    let nr = || snowglob_crystal::smp::NR.iter().map(|a| a.load(Relaxed)).collect::<Vec<_>>();
    let nr0 = nr();
    let mut v: Vec<f64> = (0..n)
        .map(|_| {
            let t = Instant::now();
            f();
            ms(t)
        })
        .collect();
    v.sort_by(f64::total_cmp);
    println!("{what:40} p50 {:8.1} ms  p99 {:8.1}  n {n}", v[n / 2], v[n - 1]);
    if let (Some(s), Some(old)) = (s, old) {
        let d: Vec<_> = stats(s)
            .iter()
            .zip(&old)
            .map(|(a, b)| (a.0, (a.1 - b.1) / n as u64))
            .filter(|x| x.1 > 0)
            .map(|x| format!("{}={}", x.0, x.1))
            .collect();
        println!("    per round: {}", d.join(" "));
        let mut c: Vec<_> = nr().iter().zip(&nr0).enumerate().map(|(i, (a, b))| ((a - b) / n as u64, i)).filter(|x| x.0 > 9).collect();
        c.sort_by(|a, b| b.cmp(a));
        println!("    calls: {}", c.iter().map(|x| format!("{}={}", x.1, x.0)).collect::<Vec<_>>().join(" "));
    }
}
pub fn main(a: &[String]) {
    let n: usize = a[1].parse().unwrap();
    native::NCPU.store(n as u64, Relaxed);
    snowglob_flake::prefault(60000);
    native::prepare(12);
    let (s, threads) = smp(image(&a[0]), n);
    watch(&s, 55);
    // With its own sandbox, for which it must not be root; PK_SANDBOX=0 is only for a comparison.
    let own = std::env::var("PK_SANDBOX").map_or(true, |v| v != "0");
    let run = format!("exec /opt/cr/shell --remote-debugging-pipe{} --no-first-run --user-data-dir=/tmp/p --disable-gpu --disable-frame-rate-limit --disable-gpu-vsync 3<&0 4>&1 </dev/null >/dev/null 2>/dev/null", if own { "" } else { " --no-sandbox" });
    let mut sp = spec(&["/bin/sh".into(), "-c".into(), run], if own { 1000 } else { 0 });
    sp.env = ["PATH=/usr/bin:/bin", "HOME=/root", "DBUS_SESSION_BUS_ADDRESS=disabled:", "DBUS_SYSTEM_BUS_ADDRESS=disabled:"]
        .map(|e| e.as_bytes().to_vec())
        .to_vec();
    (sp.cwd, sp.stdin) = (b"/root".to_vec(), Io::Pipe);
    let t = Instant::now();
    let pid = s.with(|m, _| m.spawn(sp)).unwrap();
    let mut c = Tab { pid, n: 0, buf: vec![], got: vec![], sid: String::new() };
    c.call(&s, "Browser.getVersion", "");
    let dev = ms(t);
    c.open(&s);
    c.go(&s);
    let png = c.shot(&s);
    println!(
        "{n} CPU: start to DevTools {dev:.0} ms, to first screenshot {:.0}; {}",
        ms(t),
        c.eval(&s, "document.getElementById('p').textContent+' '+navigator.hardwareConcurrency")
    );
    assert!(png.len() > 1000);
    (0..5).for_each(|_| c.go(&s));
    each_of(Some(&s), "open tab", 15, || {
        c.go(&s);
        c.shot(&s);
    });
    each_of(Some(&s), "new tab", 6, || {
        c.open(&s);
        c.go(&s);
        c.shot(&s);
    });
    if std::env::var("PK_TABS").is_ok() {
        return;
    }
    for (k, w) in WORK {
        c.go(&s);
        each(k, 5, || drop(c.eval(&s, w)));
    }
    c.go(&s);
    let png = c.shot(&s);
    println!("{}", line(&stats(&s), &stats(&s).iter().map(|x| (x.0, 0)).collect::<Vec<_>>()));
    s.freeze();
    let t = Instant::now();
    let m = s.with(|m, _| m.clone());
    // What the browser had said until then goes with the copy: `c` may hold half a message later, whose end no copy will send.
    let at = c.clone();
    println!("copy {:.2} ms, {} processes", ms(t), m.usage().procs);
    s.thaw();
    c.go(&s);
    s.finish(threads);
    for (k, what) in ["fork, first answer", "fork, screenshot", "fork, new tab, page, screenshot"].iter().enumerate() {
        let mut i = 0u8;
        each(what, 10, || {
            i += 1;
            let (f, th) = smp(unsafe { snowglob_flake::at_rest(|| m.instantiate([i; 32])) }, n);
            let mut d = at.clone();
            match k {
                0 => assert_eq!(d.eval(&f, "document.getElementById('p').textContent"), "sum 19090 fib 17711"),
                1 => assert_eq!(d.shot(&f).len(), png.len()),
                _ => {
                    d.open(&f);
                    d.go(&f);
                    d.shot(&f);
                }
            }
            std::thread::spawn(move || f.finish(th));
        });
    }
}
