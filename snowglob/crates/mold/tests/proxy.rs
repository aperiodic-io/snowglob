mod common;
use common::*;
use snowglob_mold::{pull, Error, PullRequest};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CHILD: &str = "SNOWGLOB_MOLD_PROXY_CHILD";
const FAULT: &str = "PK_PROXYDESTINATIONS";

fn fake_proxy() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                    if request.len() > 16 << 10 {
                        return;
                    }
                }
                let text = String::from_utf8_lossy(&request);
                log.lock().unwrap().push(text.lines().next().unwrap_or("").to_string());
                let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            });
        }
    });
    (address, seen)
}

fn run(fault: bool) -> (Output, Vec<String>) {
    let (address, seen) = fake_proxy();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "proxy_destinations_are_checked_individually", "--nocapture"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", std::env::var_os("HOME").unwrap_or_default())
        .env(CHILD, "1")
        .env("HTTPS_PROXY", format!("http://{address}"))
        .env("https_proxy", format!("http://{address}"))
        .env("NO_PROXY", "")
        .env("no_proxy", "");
    if let Some(v) = std::env::var_os("SSL_CERT_FILE") {
        command.env("SSL_CERT_FILE", v);
    }
    if fault {
        command.env(FAULT, "1");
    }
    let out = command.output().unwrap();
    let seen = seen.lock().unwrap().clone();
    (out, seen)
}

fn text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

fn check_pulls() {
    let layer = T::new().file("etc/passwd", b"root:x:0:0::/root:/bin/sh\n").end();
    let (store, _) = image(&[(gz(&layer), layer)], serde_json::json!({}));
    let (host, log) = serve(move |r| lookup(&store, &r.path));
    let mut listed = request(&host);
    listed.net.allow_private = false;
    listed.net.registries = Some(vec![host.clone()]);
    listed.net.private_origins = vec![host];
    pull(&listed).unwrap();
    assert!(!log.lock().unwrap().is_empty());

    for host in ["unknown.invalid", "localhost"] {
        let mut req = PullRequest::new(format!("{host}/a/b:t"));
        req.net.registries = Some(vec![host.into()]);
        req.timeout = Some(Duration::from_secs(2));
        match pull(&req) {
            Err(Error::Policy(_)) => {}
            Err(e) => panic!("{host}: {e:?}"),
            Ok(_) => panic!("{host}: pull succeeded"),
        }
    }
}

#[test]
fn proxy_destinations_are_checked_individually() {
    if std::env::var_os(CHILD).is_some() {
        check_pulls();
        return;
    }
    let (out, seen) = run(false);
    assert!(seen.is_empty(), "proxy saw {seen:?}: {}", text(&out));
    assert!(out.status.success(), "{}", text(&out));
}

#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn proxy_destination_control_is_noticed() {
    let (out, seen) = run(true);
    assert!(!out.status.success(), "the control passed: {}", text(&out));
    assert!(!seen.is_empty(), "the control reached no proxy: {}", text(&out));
}
