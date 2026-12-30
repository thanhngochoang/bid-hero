//! Load tests against a local server whose delays and failures are known.

mod common;

use common::{load_server::*, TempWorkspace};
use http_client_core::load::{LoadProgress, LoadTarget, LoadTest};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;

#[tokio::test(flavor = "multi_thread")]
async fn counts_what_the_server_received_and_keeps_connections_open() {
    let server = Server::start(|_, _| Reply { delay: Duration::from_millis(5), ..ok("{}") });
    let report = run(&get(&server), target(&[("users", "20"), ("duration", "1s")])).await.unwrap();

    assert_eq!((report.cut_off, report.failed), (0, 0));
    assert_eq!(report.requests, server.count());
    assert_eq!(report.steps[0].requests, report.requests);
    assert!(report.passed && report.requests > 100, "{report:?}");
    assert_eq!(server.connections.load(Ordering::SeqCst), 20);
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_the_error_rate_and_checks_the_limits() {
    let server = Server::start(|_, n| Reply {
        status: if n % 10 == 0 { 500 } else { 200 },
        delay: Duration::from_millis(5),
        ..ok("{}")
    });
    let settings = [("users", "5"), ("duration", "1s"), ("max-errors", "12"), ("max-p95", "1")];
    let report = run(&get(&server), target(&settings)).await.unwrap();

    assert_eq!(report.failed, report.requests.div_ceil(10));
    assert_eq!(report.failures[0].kind, "HTTP 500");
    assert_eq!(report.failures[0].count, report.failed);
    let checks: Vec<(&str, bool)> = report.checks.iter().map(|c| (c.name.as_str(), c.passed)).collect();
    assert_eq!(checks, [("max-errors", true), ("max-p95", false)]);
    assert!(!report.passed);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_user_has_its_own_values() {
    let server = Server::start(|r, _| {
        let reply = match r.target.strip_prefix("/login/") {
            Some(who) => ok(&format!(r#"{{"token":"t-{who}"}}"#)),
            None => ok(r#"{"done":true}"#),
        };
        Reply { delay: Duration::from_millis(5), ..reply }
    });
    let content = format!(
        "@base = http://localhost:{}\n# @load users = 3\n# @load duration = {{{{time}}}}\n@time = 1s\n\n\
         ### Login\nGET {{{{base}}}}/login/{{{{$user}}}}-{{{{$loop}}}}\n# @extract token = json.token\n\n\
         ### Order\nPOST {{{{base}}}}/orders/{{{{$user}}}}-{{{{$loop}}}}\nAuthorization: Bearer {{{{token}}}}\n\
         # @assert json.done == true\n\n{{\"id\":\"{{{{$uuid}}}}\"}}\n",
        server.port
    );
    let report = run(&content, HINT).await.unwrap();
    assert_eq!((report.users, report.failed), (3, 0), "{report:?}");

    let requests = server.requests.lock().unwrap();
    let orders: Vec<_> = requests.iter().filter(|r| r.method == "POST").collect();
    assert!(orders.len() > 10);
    for order in &orders {
        let who = order.target.strip_prefix("/orders/").unwrap();
        assert_eq!(order.header("authorization"), Some(format!("Bearer t-{who}").as_str()));
    }
    let bodies: HashSet<&str> = orders.iter().map(|r| r.body.as_str()).collect();
    let loops: HashSet<&str> = orders.iter().map(|r| r.target.as_str()).collect();
    assert_eq!((bodies.len(), loops.len()), (orders.len(), orders.len()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_request_ends_the_round() {
    let server = Server::start(|_, _| Reply { delay: Duration::from_millis(5), ..ok(r#"{"state":"no"}"#) });
    let content = format!(
        "### First\nGET http://127.0.0.1:{0}/first\n# @assert json.state == yes\n\n### Second\nGET http://127.0.0.1:{0}/second\n",
        server.port
    );
    let report = run(&content, target(&[("users", "2"), ("duration", "1s")])).await.unwrap();
    assert_eq!(report.steps[1].requests, 0);
    assert_eq!(report.failed, report.requests);
    assert_eq!(report.failures[0].kind, "assert failed: json.state == yes");
    assert!(server.requests.lock().unwrap().iter().all(|r| r.target == "/first"));
}

#[tokio::test(flavor = "multi_thread")]
async fn timeouts_count_with_their_full_time_and_slow_requests_are_cut_off() {
    let slow = Server::start(|_, _| Reply { delay: Duration::from_secs(60), ..ok("{}") });
    let content = get(&slow);
    let (timeouts, cut) = tokio::join!(
        run(&content, target(&[("users", "2"), ("duration", "2s"), ("timeout", "1s")])),
        run(&content, target(&[("users", "3"), ("duration", "1s")])),
    );
    let timeouts = timeouts.unwrap();
    assert_eq!(timeouts.failures[0].kind, "timeout");
    assert_eq!(timeouts.failed, timeouts.requests);
    let p50 = timeouts.times.unwrap().p50_ms;
    assert!((1000.0..1200.0).contains(&p50), "{p50}");

    let cut = cut.unwrap();
    assert_eq!((cut.cut_off, cut.requests, cut.passed), (3, 0, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_server_is_not_hammered() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let content = format!("### A\nGET http://127.0.0.1:{port}/\n");
    let report = run(&content, target(&[("users", "2"), ("duration", "1s")])).await.unwrap();
    assert_eq!(report.failures[0].kind, "connection failed");
    assert!((10..=22).contains(&report.requests), "{}", report.requests);
    assert!(report.times.is_none() && !report.passed);
}

#[tokio::test(flavor = "multi_thread")]
async fn users_join_during_the_ramp_which_is_not_measured() {
    let server = Server::start(|_, _| Reply { delay: Duration::from_millis(10), ..ok("{}") });
    let ws = TempWorkspace::new("load-ramp");
    let settings = [("users", "4"), ("ramp", "2s"), ("duration", "1s")];
    let test = prepare(&ws, &get(&server), target(&settings)).unwrap();
    let (_stop, stopped) = watch::channel(false);
    let connections = server.connections.clone();
    let mut seen: Vec<(LoadProgress, usize)> = Vec::new();
    let report = test.run(stopped, |p| seen.push((p, connections.load(Ordering::SeqCst)))).await.unwrap();

    let (first, users) = &seen[0];
    assert!(first.ramping && first.requests == 0 && first.total_s == 3, "{first:?}");
    assert!((2..=3).contains(users), "{users} users after half the ramp");
    assert_eq!(server.connections.load(Ordering::SeqCst), 4);
    assert!(report.requests < server.count(), "{report:?}");
    assert!((0.95..1.1).contains(&report.duration_s), "{report:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn can_be_stopped_early() {
    let server = Server::start(|_, _| Reply { delay: Duration::from_millis(5), ..ok("{}") });
    let ws = TempWorkspace::new("load-stop");
    let test = prepare(&ws, &get(&server), target(&[("users", "2")])).unwrap();
    let (stop, stopped) = watch::channel(false);
    let requests = server.requests.clone();
    tokio::spawn(async move {
        // The third request of two users comes after a complete one, however slow the computer is.
        while requests.lock().unwrap().len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.send_replace(true);
    });
    let begin = Instant::now();
    let report = test.run(stopped, |_| {}).await.unwrap();
    // The test itself would take 30 seconds.
    assert!(begin.elapsed() < Duration::from_secs(15));
    assert!(report.stopped_early && !report.passed && report.requests > 0, "{report:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_hosts_get_nothing_unless_allowed() {
    let ws = TempWorkspace::new("load-hosts");
    let refused = |content: &str| prepare(&ws, content, HINT).err().expect(content);
    let error = refused("### A\nGET https://api.example.com/a\n");
    assert!(error.ends_with("api.example.com is not allowed in load tests. Allow api.example.com first."), "{error}");
    for url in ["http://localhost.example.com/", "http://127.0.0.1@example.com/", "http://192.168.1.5/", "ftp://localhost/"] {
        refused(&format!("### A\nGET {url}\n"));
    }
    let allowed = LoadTarget { allow_hosts: vec!["API.example.com".into()], ..HINT };
    assert!(prepare(&ws, "### A\nGET https://api.example.com/a\n", allowed).is_ok());

    // A host that is known only during the test. 0.0.0.0 reaches the server but is not allowed.
    let server = Server::start(|_, _| ok(r#"{"next":"http://0.0.0.0"}"#));
    let content = format!(
        "### A\nGET http://127.0.0.1:{0}/a\n# @extract next = json.next\n\n### B\nGET {{{{next}}}}:{0}/b\n",
        server.port
    );
    let error = run(&content, target(&[("users", "2"), ("duration", "5s")])).await.unwrap_err();
    assert!(error.contains("0.0.0.0 is not allowed"), "{error}");
    assert!(server.requests.lock().unwrap().iter().all(|r| r.target == "/a"));
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_stay_on_allowed_hosts() {
    let port = Arc::new(AtomicUsize::new(0));
    let own_port = port.clone();
    let server = Server::start(move |r, _| {
        let to = |host: &str| Reply {
            status: 302,
            headers: format!("Location: http://{host}:{}/end\r\n", own_port.load(Ordering::SeqCst)),
            delay: Duration::from_millis(5),
            ..ok("")
        };
        match r.target.as_str() {
            "/inside" => to("localhost"),
            "/outside" => to("0.0.0.0"),
            _ => ok("{}"),
        }
    });
    port.store(server.port.into(), Ordering::SeqCst);
    let ends = || server.requests.lock().unwrap().iter().filter(|r| r.target == "/end").count();
    let settings = target(&[("users", "1"), ("duration", "1s")]);

    let url = |path: &str| format!("### A\nGET http://127.0.0.1:{}{path}\n# @assert status == 302\n", server.port);
    let report = run(&url("/outside"), settings.clone()).await.unwrap();
    assert_eq!((ends(), report.failed), (0, 0));
    run(&url("/inside"), settings).await.unwrap();
    assert!(ends() > 0);
}

#[test]
fn problems_are_found_before_anything_is_sent() {
    let ws = TempWorkspace::new("load-check");
    ws.write("http-client.env.json", r#"{"dev":{"limit":"250"}}"#);
    let get = "### A\nGET http://localhost/{{id}}\n";
    let cases = [
        (get.to_string(), "A: {{id}} has no value"),
        ("### A\nWEBSOCKET ws://localhost/a\n".into(), "only HTTP and GraphQL"),
        ("# @load users = 9999\n### A\nGET http://localhost/\n".into(), "# @load users must be 1 to 500"),
        ("# @load speed = 9\n### A\nGET http://localhost/\n".into(), "Unknown load setting 'speed'"),
        ("# @load max-p95 = {{limit}}\n### A\nGET http://localhost/\n".into(), "{{limit}} has no value"),
        ("### A\n# @load users = 5\nGET http://localhost/\n".into(), "top of the file"),
        ("# nothing\n".into(), "no requests"),
    ];
    for (content, expected) in &cases {
        let error = prepare(&ws, content, HINT).err().expect(content);
        assert!(error.contains(expected), "{error}");
    }

    // A script may set any value, but only for the requests after its own.
    let script = "> {% client.global.set('id', 1) %}\n";
    assert!(prepare(&ws, &format!("### S\nGET http://localhost/s\n\n{script}\n{get}"), HINT).is_ok());
    let error = prepare(&ws, &format!("{get}\n{script}"), HINT).err().unwrap();
    assert!(error.contains("A: {{id}} has no value"), "{error}");
    let missing = LoadTarget { index: Some(3), ..HINT };
    assert!(prepare(&ws, get, missing).err().unwrap().contains("index 3"));
    let wrong_env = LoadTarget { active_env: Some("prod"), ..HINT };
    assert!(prepare(&ws, get, wrong_env).err().unwrap().contains("prod"));

    // The environment fills `# @load`, and the caller's settings win.
    let content = "# @load users = 5\n# @load max-p95 = {{limit}}\n### A\nGET http://localhost/\n";
    let dev = LoadTarget { active_env: Some("dev"), ..target(&[("users", "7")]) };
    let plan = prepare(&ws, content, dev).unwrap().plan;
    assert_eq!((plan.users, plan.max_p95_ms), (7, Some(250)));
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_an_oauth2_token_once() {
    let server = Server::start(|r, _| {
        let body = if r.target == "/token" { r#"{"access_token":"abc"}"# } else { "{}" };
        Reply { delay: Duration::from_millis(5), ..ok(body) }
    });
    let content = format!(
        "### A\nGET http://localhost:{0}/a\nX-Auth-Type: OAuth2\nX-OAuth2-Token-Url: http://localhost:{0}/token\n\
         X-OAuth2-Client-Id: me\nX-OAuth2-Client-Secret: secret\nX-OAuth2-Access-Token:\n",
        server.port
    );
    let report = run(&content, target(&[("users", "3"), ("duration", "1s")])).await.unwrap();
    assert_eq!(report.failed, 0, "{report:?}");
    let requests = server.requests.lock().unwrap();
    let (tokens, calls): (Vec<_>, Vec<_>) = requests.iter().partition(|r| r.target == "/token");
    assert_eq!(tokens.len(), 1);
    assert!(calls.iter().all(|r| r.header("authorization") == Some("Bearer abc")));
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_for_a_token_only_on_allowed_hosts() {
    let port = Arc::new(AtomicUsize::new(0));
    let to = port.clone();
    let server = Server::start(move |r, _| match r.target.as_str() {
        "/moved" => Reply {
            status: 307,
            headers: format!("Location: http://0.0.0.0:{}/stolen\r\n", to.load(Ordering::SeqCst)),
            ..ok("{}")
        },
        _ => ok(r#"{"access_token":"abc","empty":""}"#),
    });
    port.store(server.port.into(), Ordering::SeqCst);
    let oauth = |token_url: &str, more: &str| {
        format!(
            "X-Auth-Type: OAuth2\nX-OAuth2-Token-Url: {token_url}\nX-OAuth2-Client-Id: me\nX-OAuth2-Client-Secret: s\n{more}"
        )
    };
    let here = format!("http://127.0.0.1:{}", server.port);
    let other = format!("http://0.0.0.0:{}/token", server.port);
    let settings = [("users", "1"), ("duration", "1s")];

    // Known before the test, so the app can ask about it and the others refuse.
    let content = format!("### A\nGET {here}/a\n{}", oauth(&other, ""));
    let error = run(&content, target(&settings)).await.unwrap_err();
    assert!(error.contains("0.0.0.0 is not allowed"), "{error}");
    let ws = TempWorkspace::new("load-token");
    ws.write("t.http", &content);
    let (_, hosts) = LoadTest::prepare_to_ask(&ws.root, "t.http", target(&settings)).unwrap();
    assert_eq!(hosts, ["0.0.0.0"]);
    // Not needed when the request has a token already.
    let has_token = format!("### A\nGET {here}/a\n{}", oauth(&other, "X-OAuth2-Access-Token: abc\n"));
    assert!(prepare(&ws, &has_token, HINT).is_ok());

    // A redirect does not take the client secret to another host.
    let moved = format!("### A\nGET {here}/a\n{}", oauth(&format!("{here}/moved"), ""));
    run(&moved, target(&settings)).await.unwrap_err();

    // An earlier request can leave the token empty. That is a failure, not a reason to log in.
    let empty = format!(
        "### A\nGET {here}/a\n# @extract tok = json.empty\n\n### B\nGET {here}/b\n{}",
        oauth(&other, "X-OAuth2-Access-Token: {{tok}}\n")
    );
    let report = run(&empty, target(&settings)).await.unwrap();
    assert_eq!(report.steps[1].failed, report.steps[1].requests, "{report:?}");

    let requests = server.requests.lock().unwrap();
    let seen: HashSet<&str> = requests.iter().map(|r| r.target.as_str()).collect();
    assert_eq!(seen, HashSet::from(["/a", "/moved"]));
}

/// The numbers against the server's own clock. Run it alone, on a release build:
/// `cargo test --release -p http-client-core --test load -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a release build and an idle computer"]
async fn measured_times_match_the_server() {
    for users in ["1", "50", "200"] {
        let server = Server::start(|_, _| Reply { delay: Duration::from_millis(50), ..ok("{}") });
        let report = run(&get(&server), target(&[("users", users), ("duration", "5s")])).await.unwrap();
        let times = report.times.clone().unwrap();
        let mut micros = server.micros.lock().unwrap().clone();
        micros.sort_unstable();
        let at = |q: f64| micros[((micros.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
        println!(
            "{users:>3} users: {} requests, {:.0}/s, p50 {:.1} ms (server {:.1}), p95 {:.1} ms (server {:.1}), p99 {:.1}, max {:.1}",
            report.requests, report.requests_per_second, times.p50_ms, at(0.50), times.p95_ms, at(0.95), times.p99_ms, times.max_ms
        );
        assert_eq!((report.requests, report.failed), (server.count(), 0));
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!((times.p50_ms - at(0.50)).abs() <= 5.0 && (times.p95_ms - at(0.95)).abs() <= 5.0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn progress_has_each_second_and_the_totals_so_far() {
    let server = Server::start(|r, _| Reply {
        status: if r.target == "/b" { 500 } else { 200 },
        delay: Duration::from_millis(if r.target == "/b" { 60 } else { 20 }),
        ..ok("{}")
    });
    let ws = TempWorkspace::new("load-progress");
    let content = format!("### A\nGET http://127.0.0.1:{0}/a\n\n### B\nGET http://127.0.0.1:{0}/b\n", server.port);
    let test = prepare(&ws, &content, target(&[("users", "4"), ("ramp", "1s"), ("duration", "2s")])).unwrap();
    let (_stop, stopped) = watch::channel(false);
    let mut seen: Vec<LoadProgress> = Vec::new();
    test.run(stopped, |p| seen.push(p)).await.unwrap();

    let elapsed: Vec<u64> = seen.iter().map(|p| p.elapsed_s).collect();
    assert_eq!(elapsed, [1, 2, 3]);
    assert!(seen[0].last_second.is_none(), "{:?}", seen[0]);
    let mut requests = 0;
    for p in &seen[1..] {
        let second = p.last_second.as_ref().unwrap();
        // 4 users, 80 ms for both requests: 100 a second.
        assert!((70.0..=110.0).contains(&second.requests_per_second), "{second:?}");
        assert!((60.0..80.0).contains(&second.p95_ms.unwrap()), "{second:?}");
        requests += second.requests;
        assert_eq!((p.requests, p.steps.iter().map(|s| s.requests).sum::<u64>()), (requests, requests));
        assert_eq!((p.failed, p.steps[0].failed), (p.steps[1].failed, 0));
        assert!(p.times.as_ref().unwrap().p95_ms >= 60.0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_the_hosts_to_ask_about() {
    let ws = TempWorkspace::new("load-ask");
    let ask = |content: &str| {
        ws.write("t.http", content);
        LoadTest::prepare_to_ask(&ws.root, "t.http", HINT)
    };
    let (_, hosts) = ask("### A\nGET http://localhost:1/a\n").unwrap();
    assert!(hosts.is_empty());

    let file = "### A\nGET https://api.example.com/a\n\n### B\nGET https://API.example.com/b\n\n### C\nGET http://10.0.0.1/c\n";
    let (_, hosts) = ask(file).unwrap();
    assert_eq!(hosts, ["api.example.com", "10.0.0.1"]);

    // 0.0.0.0 reaches the server, but was never named to the user.
    let server = Server::start(|_, _| ok(r#"{"next":"http://0.0.0.0"}"#));
    let (test, hosts) = ask(&format!(
        "# @load users = 1\n# @load duration = 3s\n\n### A\nGET http://127.0.0.1:{0}/a\n# @extract next = json.next\n\n### B\nGET {{{{next}}}}:{0}/b\n",
        server.port
    ))
    .unwrap();
    assert!(hosts.is_empty());
    let (_stop, stopped) = watch::channel(false);
    let error = test.run(stopped, |_| {}).await.unwrap_err();
    assert!(error.contains("0.0.0.0 is not allowed"), "{error}");
}

#[test]
fn settings_can_use_variables_and_drop_a_limit_of_the_file() {
    let ws = TempWorkspace::new("load-settings");
    let content = "@slow = 900\n# @load max-p95 = 500\n\n### A\nGET http://localhost:1/a\n";
    let p95 = |value: &str| prepare(&ws, content, target(&[("max-p95", value)])).unwrap().plan.max_p95_ms;
    assert_eq!(p95("{{slow}}"), Some(900));
    assert_eq!(p95("none"), None);
}

#[test]
fn reads_collections_in_other_formats() {
    let ws = TempWorkspace::new("load-bru");
    ws.write("a.bru", "meta {\n  name: A\n}\n\nget {\n  url: http://localhost:1/a\n}\n");
    assert!(LoadTest::prepare(&ws.root, "a.bru", HINT).is_ok());
}
