//! A script that cannot be interrupted. Alone in this file, because it keeps running until the
//! process ends.

mod common;

use common::{load_server::*, TempWorkspace};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Not `#[tokio::test]`, which would wait for the stuck scripts.
#[test]
fn a_stuck_script_ends_the_test() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = Server::start(|_, _| ok("{}"));
    // Backtracks for a very long time, and cannot be interrupted.
    let content = scripted(&server, "/stuck", "/^(a+)+$/.test('a'.repeat(60) + 'b')");

    let begin = Instant::now();
    // More users than scripts that can run at once.
    let run_all = run(&content, target(&[("users", "50"), ("duration", "15s")]));
    let error = runtime.block_on(run_all).unwrap_err();
    assert!(error.contains("/stuck") && error.contains("5 seconds"), "{error}");
    assert!((4..8).contains(&begin.elapsed().as_secs()), "{:?}", begin.elapsed());

    // Stopping does not wait for it either.
    let ws = TempWorkspace::new("load-stuck");
    let test = prepare(&ws, &content, target(&[("users", "1"), ("duration", "60s")])).unwrap();
    let (stop, stopped) = watch::channel(false);
    let begin = Instant::now();
    runtime.spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        stop.send_replace(true);
    });
    let _ = runtime.block_on(test.run(stopped, |_| {}));
    assert!(begin.elapsed() < Duration::from_secs(8), "{:?}", begin.elapsed());
    runtime.shutdown_background();
}
