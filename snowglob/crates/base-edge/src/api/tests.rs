//! What the door lets through, and with which words it refuses. The words are what clients know a refusal by.
use super::exec::{Command, Exec, Target};
use super::sessions::{Create, Limit};
use super::*;
use std::time::Duration;

fn refused<T: std::fmt::Debug>(r: Result<T, Fail>) -> (u16, String) {
    r.expect_err("refused")
}

#[test]
fn routes_cover_the_api_and_nothing_else() {
    use Route::*;
    let r = |m, p: &str| format!("{:?}", route(m, &p.split('/').skip(1).collect::<Vec<_>>()));
    assert_eq!(r("GET", "/healthz"), format!("{Health:?}"));
    assert_eq!(r("POST", "/v1/sessions/a/exec"), "V1(Exec(\"a\"))");
    assert_eq!(r("POST", "/v1/sessions/a/exec/stream"), "V1(Stream(\"a\"))");
    assert_eq!(r("GET", "/v1/sessions/a/exec"), "V1(NoOperation(405))");
    assert_eq!(r("GET", "/v1/sessions/a/b/c/d"), "V1(NoOperation(404))");
    assert_eq!(r("GET", "/v1/nothing"), "V1(NoEndpoint)");
    assert_eq!(r("DELETE", "/v1/templates/default"), "V1(Templates(DeleteDefault))");
    assert_eq!(r("PUT", "/v1/templates"), "V1(Templates(NotAllowed))");
    assert_eq!(r("DELETE", "/api/console/keys/k1"), "Console(RevokeKey(\"k1\"))");
    assert_eq!(r("GET", "/api/other"), format!("{NoEndpoint:?}"));
    assert_eq!(r("GET", "/index.html"), format!("{Asset:?}"));
    assert!(routes::console("POST", &["login"]).open() && !routes::console("GET", &["keys"]).open());
}
#[test]
fn a_demo_token_reaches_only_its_own_few_routes() {
    assert_eq!(routes::demo_may("POST", &["sessions"]), Ok(()));
    assert_eq!(routes::demo_may("POST", &["sessions", "demo-1", "exec", "stream"]), Ok(()));
    assert_eq!(refused(routes::demo_may("POST", &["sessions", "mine", "exec"])).1, routes::NOT_YOURS);
    assert_eq!(refused(routes::demo_may("POST", &["sessions", "demo-1", "fork"])).1, "demo tokens cannot do this");
    assert_eq!(refused(routes::demo_may("GET", &["sessions"])).0, 403);
}
#[test]
fn a_body_is_an_object_with_known_fields() {
    assert_eq!(refused(Create::parse(b"[1]", false)), (400, "the body must be a JSON object".into()));
    assert_eq!(refused(Create::parse(b"{\"sesion_id\":\"a\"}", false)).1, "unknown field 'sesion_id'");
    assert_eq!(refused(Create::parse(b"{\"limits\":{\"cpu\":1}}", false)).1, "unknown field 'limits.cpu'");
    assert!(refused(Create::parse(b"{", false)).1.starts_with("not JSON"));
    assert_eq!(Create::parse(b"", false), Ok(Create::plain()), "no body is {{}}");
}
#[test]
fn what_a_new_session_may_ask_for() {
    let c =
        Create::parse(br#"{"session_id":"a-1","env":{"K":"v"},"template":"t","expires_after_s":60,"limits":{"cpu_s":5,"cpu_s":7}}"#, false)
            .unwrap();
    assert_eq!((c.name().map(|n| n.as_str()), c.env().pairs(), c.template().name()), (Some("a-1"), &[("K".into(), "v".into())][..], "t"));
    assert_eq!((c.limits().idle_s(), c.limits().set()), (60, &[(Limit::CpuS, 5), (Limit::CpuS, 7)][..]), "in order: the last one counts");
    for (b, why) in [
        (r#"{"session_id":".a"}"#, "'session_id' must be 1-64 letters, digits, '-', '_' or '.'"),
        (r#"{"session_id":1}"#, "'session_id' must be a string"),
        (r#"{"env":{"A=B":"x"}}"#, "invalid variable name or value in 'env'"),
        (r#"{"env":{"A":1}}"#, "'env' must be an object of strings"),
        (r#"{"template":1}"#, "'template' must be a string"),
        (r#"{"expires_after_s":0}"#, "'expires_after_s' must be 1 to 31536000"),
        (r#"{"limits":{"output_kib":4294967296}}"#, "limit 'output_kib' must be a positive integer"),
        (r#"{"limits":3}"#, "'limits' must be an object"),
        (r#"{"network":[]}"#, "'network' must be an object"),
    ] {
        assert_eq!(refused(Create::parse(b.as_bytes(), false)), (400, why.into()), "{b}");
    }
    let hosts = |n: usize| format!(r#"{{"network":{{"allow":[{}]}}}}"#, vec![r#"{"host":"a.example.com"}"#; n].join(","));
    assert!(Create::parse(hosts(2000).as_bytes(), false).is_ok(), "50 KiB");
    assert_eq!(refused(Create::parse(hosts(3000).as_bytes(), false)), (400, "'network' is longer than 64 KiB".into()));
    assert_eq!(refused(Create::parse(br#"{"template":"t"}"#, true)).0, 403, "a demo token has the default only");
    assert!(Create::parse(br#"{"template":"default"}"#, true).is_ok());
}
#[test]
fn a_command_and_where_it_runs() {
    let e = Exec::parse(br#"{"command":"ls","timeout_ms":7200000}"#, "s", false, false).unwrap();
    assert_eq!(e.call().timeout(), Duration::from_secs(3600), "an hour at most");
    assert_eq!(e.target(), Ok(&Target::Named));
    let demo = Exec::parse(br#"{"command":"ls","timeout_ms":60000}"#, "s", false, true).unwrap();
    assert_eq!(demo.call().timeout(), Duration::from_secs(5));
    // A wrong template is no fault where none is made.
    assert_eq!(Exec::parse(br#"{"command":"ls","template":5}"#, "s", false, false).unwrap().target(), Ok(&Target::Named));
    let t = Exec::parse(br#"{"command":"ls","template":5,"ephemeral":true}"#, "s", false, false).unwrap();
    assert_eq!(refused(t.target()).1, "'template' must be a string");
    let m = Exec::parse(br#"{"command":"ls","create_if_missing":true}"#, ".bad", false, false).unwrap();
    assert!(matches!(m.target(), Ok(Target::OrMake(Err((400, _))))), "the name counts only where one is made");
    for (b, rpc, why) in [
        (r#"{}"#, false, "'command' is required"),
        (r#"{"command":""}"#, false, "'command' is required"),
        (r#"{"command":"a\u0000b"}"#, false, "'command' is required"),
        (r#"{"command":"ls","timeout_ms":0}"#, false, "'timeout_ms' must be a positive integer"),
        (r#"{"code":"1","payload":"2"}"#, true, "exactly one of 'code' and 'payload' is required"),
        (r#"{}"#, true, "exactly one of 'code' and 'payload' is required"),
        (r#"{"code":"1","hot_grace_ms":-1}"#, true, "'hot_grace_ms' must be a whole number"),
        (r#"{"code":"1","command":"ls"}"#, true, "unknown field 'command'"),
    ] {
        assert_eq!(refused(Exec::parse(b.as_bytes(), "s", rpc, false)), (400, why.into()), "{b}");
    }
    let r = Exec::parse(br#"{"payload":"p"}"#, "s", true, false).unwrap();
    assert!(matches!(r.call().command(), Command::Rpc { code: None, payload: Some(_), .. }));
}
#[test]
fn copies() {
    let f = fork::Fork::parse(br#"{"session_id":"c","count":3}"#).unwrap();
    assert_eq!(f.names(|| unreachable!()).unwrap().iter().map(|n| n.as_str()).collect::<Vec<_>>(), ["c-1", "c-2", "c-3"]);
    assert_eq!(fork::Fork::parse(b"{}").unwrap().names(|| "s-r".into()).unwrap()[0].as_str(), "s-r");
    assert_eq!(refused(fork::Fork::parse(br#"{"session_id":"..x"}"#).unwrap().names(String::new)).0, 400);
    assert_eq!(
        refused(fork::Fork::parse(br#"{"exact":true,"fresh":"strict"}"#)).1,
        "'exact' repeats everything, so 'fresh' cannot be \"strict\""
    );
    assert_eq!(refused(fork::Fork::parse(br#"{"count":257}"#)).1, "'count' must be 1 to 256");
    assert_eq!(refused(fork::Fork::parse(br#"{"exact":1}"#)).1, "'exact' must be true or false");
    assert_eq!(refused(fork::Fork::parse(br#"{"fresh":"yes"}"#)).1, "'fresh' must be \"strict\"");
}
#[test]
fn paths_stay_in_work() {
    for (p, want) in [("a", "/work/a"), ("a/./b//c", "/work/a/b/c"), ("a/../b", "/work/b"), ("/work/x", "/work/x")] {
        assert_eq!(files::WorkPath::of(Some(p)).unwrap().as_str(), want);
    }
    for p in ["", "..", "../x", "a/../../x", "/etc/passwd", "a/", "/work/", "/work/../etc/x", "x\0"] {
        assert!(files::WorkPath::of(Some(p)).is_err(), "{p:?}");
    }
    assert!(files::WorkPath::of(None).is_err());
    assert_eq!(refused(files::upload(Some("a"), &vec![0; files::MAX_FILE + 1])).0, 413);
    assert_eq!(refused(files::upload(Some("/etc/x"), &vec![0; files::MAX_FILE + 1])).0, 400, "the path first");
}
#[test]
fn history_services_and_the_console() {
    assert_eq!(refused(versions::branch(br#"{"name":""}"#)).1, "'name' must be a string of 1 to 128 bytes");
    assert_eq!(versions::checkout(br#"{"name":"b","fresh":"strict"}"#).map(|c| c.1), Ok(true));
    assert_eq!((versions::undo(b""), versions::undo(b"{}")), (Ok(false), Ok(false)));
    assert_eq!(refused(versions::undo(br#"{"name":"x"}"#)).1, "unknown field 'name'");
    assert_eq!(services::timers("80", br#"{"sleep_through_timers":true}"#), Ok((80, true)));
    assert_eq!(refused(services::timers("x", br#"{"sleep_through_timers":true}"#)).0, 400);
    assert_eq!((services::which("all"), services::which("22")), (Ok(None), Ok(Some(22))));
    assert_eq!(refused(services::which("-1")).1, "port must be a number or 'all'");
    assert_eq!(nothing(b""), Ok(()));
    assert!(nothing(b"{\"a\":1}").is_err());
    assert_eq!(console::login(br#"{"token":5}"#), Ok(None));
    assert_eq!(console::key_label(b"").as_deref(), Ok("default"));
    assert_eq!(console::key_label(format!("{{\"label\":\"{}\"}}", "é".repeat(100)).as_bytes()).map(|l| l.chars().count()), Ok(80));
    assert_eq!(console::burst(br#"{"count":100000}"#, 500), Ok(500));
    assert_eq!(console::burst(br#"{"count":0}"#, 500), Ok(1));
    assert_eq!(refused(console::playground(b"{}")).1, "'code' is required");
}
#[test]
fn a_template_to_build() {
    let b = templates::Build::parse(br#"{"name":"t","image":"alpine","samples":[1]}"#, 4096).unwrap();
    assert_eq!((b.size_mib(), b.size_given()), (2048, false));
    assert_eq!(refused(b.rest_of()).1, "'samples' must be shell commands", "known only after the server has looked");
    assert_eq!(refused(templates::Build::parse(br#"{"name":"default","image":"a"}"#, 4096)).0, 400);
    assert_eq!(refused(templates::Build::parse(br#"{"name":"t","image":"a","size_mib":8192}"#, 4096)).1, "'size_mib' must be 32 to 4096");
    assert_eq!(refused(templates::Build::parse(br#"{"name":"t","image":"a","auth":{"user":"u"}}"#, 4096)).1, "unknown field 'auth.user'");
    let m = templates::Build::parse(br#"{"name":"t","image":"a","memory_mib":8}"#, 4096).unwrap();
    assert_eq!(refused(m.rest_of()).1, "'memory_mib' must be at least 16");
}
#[test]
fn lines_of_the_socket() {
    use socket::{line, Op};
    assert!(line(b"{").is_none());
    let l = line(br#"{"op":"interrupt","id":7,"x":1}"#).unwrap();
    assert!(l.interrupt() && l.id() == &crate::json::J::Int(7) && l.op().is_err(), "an interrupt, though a wrong one");
    assert_eq!(line(br#"{"op":"stop_service","port":22}"#).unwrap().op(), &Ok(Op::StopService("22".into(), Some(22))));
    assert_eq!(line(br#"{"op":"branch"}"#).unwrap().op(), &Err((400, "'name' is required".into())));
    assert_eq!(line(br#"{"op":"fly"}"#).unwrap().op(), &Err((400, "unknown op 'fly'".into())));
}
#[test]
fn a_public_address_is_written_as_browsers_do() {
    use console::public_origin;
    for (url, origin) in [
        ("https://snowglob.example.com", "https://snowglob.example.com"),
        ("HTTPS://Snowglob.Example.com:443/", "https://snowglob.example.com"),
        ("http://h:80", "http://h"),
        ("http://h:443", "http://h:443"),
        ("https://h:8443", "https://h:8443"),
        ("http://[::1]:8787", "http://[::1]:8787"),
        ("https://[2001:DB8:0::1]", "https://[2001:db8::1]"),
    ] {
        assert_eq!(public_origin(url).as_deref(), Ok(origin), "{url}");
    }
    for url in [
        "",
        "snowglob.example.com",
        "ftp://h",
        "https://",
        "https://h/console",
        "https://u@h",
        "https://h:0",
        "https://h:x",
        "https://h:",
        "https://h:+1",
        "https://h:70000",
        "https://[::1",
        "https://[x]",
        "https://h h",
        "https://h?x",
        "https://h//",
        "null",
    ] {
        assert!(public_origin(url).is_err(), "{url}: {:?}", public_origin(url));
    }
}
