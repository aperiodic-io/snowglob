//! Latency over HTTP: `httpload HOST:PORT KEY N [CONNECTIONS]`. Results are checked.
use snowglob_base_server::run::Client;
use snowglob_base_server::util::J;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (n, conns): (usize, usize) = (a[3].parse().unwrap(), a.get(4).map_or(1, |c| c.parse().unwrap()));
    let rpc: &[u8] = br#"{"code":"print('hello')","ephemeral":true}"#;
    let exec: &[u8] = br#"{"command":"echo hello","ephemeral":true}"#;
    let kept: &[u8] = br#"{"command":"echo hello","create_if_missing":true}"#;
    let cases = [
        ("GET /healthz (HTTP alone)", "GET", "/healthz", &b""[..]),
        ("GET /v1/sessions/x (with auth)", "GET", "/v1/sessions/none", b""),
        ("python print, new machine", "POST", "/v1/sessions/e/rpc", rpc),
        ("sh echo, new machine", "POST", "/v1/sessions/e/exec", exec),
        ("sh echo, same machine, durable", "POST", "/v1/sessions/load/exec", kept),
    ];
    for (name, method, path, body) in cases {
        let t0 = Instant::now();
        let ts: Vec<_> = (0..conns)
            .map(|i| {
                let (host, key, path) = (a[1].clone(), a[2].clone(), path.replace("load", &format!("load{i}")));
                std::thread::spawn(move || {
                    let mut c = Client::new(&host, &key).unwrap();
                    let mut v = vec![];
                    for i in 0..n + 20 {
                        let t = Instant::now();
                        let (st, b) = c.call(method, &path, body).unwrap();
                        let ns = t.elapsed().as_nanos() as u64;
                        if method == "POST" {
                            let j = J::parse(&b).unwrap();
                            assert_eq!((st, j.get("result").get("output").str()), (200, Some("hello\n")), "{j}");
                        }
                        // The first requests fill caches.
                        if i >= 20 {
                            v.push(ns);
                        }
                    }
                    v
                })
            })
            .collect();
        let mut v: Vec<u64> = ts.into_iter().flat_map(|t| t.join().unwrap()).collect();
        v.sort_unstable();
        let q = |q: f64| v[((v.len() as f64 * q) as usize).min(v.len() - 1)] as f64 / 1e3;
        println!(
            "{name:34} min {:8.1}  p50 {:8.1}  p95 {:8.1}  p99 {:8.1} us  {:7.0}/s",
            q(0.0),
            q(0.5),
            q(0.95),
            q(0.99),
            v.len() as f64 / t0.elapsed().as_secs_f64()
        );
    }
}
