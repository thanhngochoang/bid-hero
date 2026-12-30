//! Load tests of requests with `> {% %}` scripts. Not in `load.rs`: they keep the processors
//! busy, which would disturb the times measured there.

mod common;

use common::{load_server::*, TempWorkspace};
use http_client_core::{
    collection_runner::run_collection_file,
    load::{LoadReport, LoadTarget, LoadTest},
};
use std::{collections::HashMap, time::Duration};
use tokio::sync::watch;

#[tokio::test(flavor = "multi_thread")]
async fn script_values_belong_to_one_user_and_one_round() {
    let server = Server::start(|r, _| {
        let who = r.target.strip_prefix("/login/").unwrap_or_default();
        Reply { delay: Duration::from_millis(5), ..ok(&format!(r#"{{"token":"t-{who}"}}"#)) }
    });
    // The second script sees what the first one and `# @extract` stored, and nothing of the last round.
    let content = format!(
        "### Login\nGET http://127.0.0.1:{0}/login/{{{{$user}}}}-{{{{$loop}}}}\n# @extract copy = json.token\n\n\
         > {{%\n client.test('new round', function () {{ client.assert(client.global.get('late') === null) }});\n\
         client.global.set('token', response.body.token + '/' + client.global.get('copy')); %}}\n\n\
         ### Order\nGET http://127.0.0.1:{0}/orders/{{{{$user}}}}-{{{{$loop}}}}\nAuthorization: {{{{token}}}}\n\n\
         > {{% client.global.set('late', client.global.get('token')); %}}\n",
        server.port
    );
    let report = run(&content, target(&[("users", "3"), ("duration", "1s")])).await.unwrap();
    assert_eq!(report.failed, 0, "{report:?}");

    let requests = server.requests.lock().unwrap();
    let orders: Vec<_> = requests.iter().filter(|r| r.target.starts_with("/orders/")).collect();
    assert!(orders.len() > 6, "{}", orders.len());
    for order in orders {
        let who = order.target.strip_prefix("/orders/").unwrap();
        assert_eq!(order.header("authorization"), Some(format!("t-{who}/t-{who}").as_str()));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_and_broken_scripts_are_counted_and_end_the_round() {
    let server = Server::start(|r, n| Reply {
        status: if r.target == "/500" { 500 } else { 200 },
        delay: Duration::from_millis(5),
        ..ok(&format!(r#"{{"even":{}}}"#, n % 2 == 0))
    });
    let settings = || target(&[("users", "1"), ("duration", "1s")]);
    let next = scripted(&server, "/next", "");
    let after = |report: &LoadReport| report.steps[1].requests;

    let test = "client.test('is even', function () { client.assert(response.body.even, 'odd') });";
    let report = run(&scripted(&server, "/a", test), settings()).await.unwrap();
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].kind, "test failed: is even");
    assert_eq!((report.failures[0].count, report.failed), (report.requests / 2, report.requests / 2));

    let report = run(&(scripted(&server, "/b", "response.body.no.such") + &next), settings()).await.unwrap();
    assert!(report.failures[0].kind.starts_with("script error: "), "{report:?}");
    assert_eq!((report.failed, after(&report)), (report.requests, 0));

    // Already a failure, so the script does not run.
    let report = run(&(scripted(&server, "/500", test) + &next), settings()).await.unwrap();
    assert_eq!((report.failures.len(), report.failures[0].kind.as_str()), (1, "HTTP 500"));

    // Nobody knows the names of a script's values before the test.
    let unset = format!("### Next\nGET http://127.0.0.1:{}/{{{{typo}}}}\n", server.port);
    let report = run(&(scripted(&server, "/c", "client.global.set('type', 1)") + &unset), settings()).await.unwrap();
    assert_eq!(report.failures[0].kind, "{{typo}} has no value");
}

#[tokio::test(flavor = "multi_thread")]
async fn passes_and_fails_like_the_collection_runner() {
    let server = Server::start(|r, _| Reply {
        status: if r.target == "/404" { 404 } else { 200 },
        headers: "Content-Type: application/json\r\n".into(),
        delay: Duration::from_millis(5),
        ..ok(r#"{"id":7,"items":[1,2]}"#)
    });
    let scripts = [
        ("/pass", "client.test('id', function () { client.assert(response.body.id === 7) })"),
        ("/type", "client.test('json', function () { client.assert(response.contentType.mimeType === 'application/json') })"),
        ("/fails", "client.test('items', function () { client.assert(response.body.items.length === 3) })"),
        ("/404", "client.test('missing', function () { client.assert(response.status === 404) })"),
        ("/throws", "throw new Error('no')"),
        ("/syntax", "client.test('open', function () {"),
        ("/exit", "client.exit(); throw new Error('not reached')"),
        ("/loop", "while (true) {}"),
    ];
    let content: String = scripts.iter().map(|(path, script)| scripted(&server, path, script)).collect();
    let ws = TempWorkspace::new("load-same");
    ws.write("t.http", &content);
    let runner = run_collection_file(&ws.root, "t.http", None).await.unwrap();

    let mut passed = HashMap::new();
    for (index, (path, _)) in scripts.iter().enumerate() {
        let one = LoadTarget { index: Some(index), ..target(&[("users", "1"), ("duration", "1s")]) };
        let report = LoadTest::prepare(&ws.root, "t.http", one).unwrap();
        let (_stop, stopped) = watch::channel(false);
        let report = report.run(stopped, |_| {}).await.unwrap();
        assert!(report.requests > 0 && (report.failed == 0 || report.failed == report.requests), "{path} {report:?}");
        passed.insert(*path, report.failed == 0);
    }
    for (index, (path, _)) in scripts.iter().enumerate() {
        assert_eq!(passed[path], runner.steps[index].passed, "{path}");
    }
    assert_eq!(passed.values().filter(|p| **p).count(), 3);
}

/// Loops for a while, below the limit that stops endless loops.
const SLOW: &str = "for (var i = 0; i < 900000; i++) {}";

#[tokio::test(flavor = "multi_thread")]
async fn slow_scripts_do_not_count_as_response_time_but_give_a_warning() {
    let server = Server::start(|_, _| Reply { delay: Duration::from_millis(20), ..ok("{}") });
    let settings = || target(&[("users", "20"), ("duration", "1s")]);
    let slow = run(&scripted(&server, "/a", SLOW), settings()).await.unwrap();
    assert!(slow.times.clone().unwrap().p95_ms < 40.0, "{slow:?}");
    assert!(slow.warnings.iter().any(|w| w.contains("scripts")), "{slow:?}");

    let server = Server::start(|_, _| Reply { delay: Duration::from_millis(300), ..ok("{}") });
    let light = run(&scripted(&server, "/a", "client.log(1)"), target(&[("users", "1"), ("duration", "1s")])).await;
    assert!(light.unwrap().warnings.iter().all(|w| !w.contains("scripts")));
}

/// Like `measured_times_match_the_server`, with a script that reads 6 KB of JSON.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a release build and an idle computer"]
async fn measured_times_match_the_server_with_scripts() {
    let items: Vec<String> =
        (0..100).map(|i| format!(r#"{{"id":{i},"name":"Item number {i}","price":{i}.5,"open":true}}"#)).collect();
    let body = format!(r#"{{"items":[{}],"token":"abc"}}"#, items.join(","));
    println!("{} bytes", body.len());
    let script = "client.test('ok', function () { client.assert(response.status === 200) });\n\
                  client.test('items', function () { client.assert(response.body.items.length === 100) });\n\
                  client.global.set('token', response.body.token);";
    for users in ["50", "200"] {
        let body = body.clone();
        let server = Server::start(move |_, _| Reply { delay: Duration::from_millis(50), ..ok(&body) });
        let content = scripted(&server, "/a", script);
        let report = run(&content, target(&[("users", users), ("duration", "5s")])).await.unwrap();
        let times = report.times.clone().unwrap();
        let mut micros = server.micros.lock().unwrap().clone();
        micros.sort_unstable();
        let at = |q: f64| micros[((micros.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
        println!(
            "{users:>3} users: {:.0}/s, p50 {:.1} ms (server {:.1}), p95 {:.1} ms (server {:.1}), {:?}",
            report.requests_per_second, times.p50_ms, at(0.50), times.p95_ms, at(0.95), report.warnings
        );
        assert_eq!((report.requests, report.failed), (server.count(), 0));
        assert!((times.p50_ms - at(0.50)).abs() <= 5.0 && (times.p95_ms - at(0.95)).abs() <= 5.0);
    }
}
