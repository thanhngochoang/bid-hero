//! App recording: script validation, output path rules, the local socket client, and the
//! guarantee that a recorded request only ever reaches the local mock server.

mod common;

use common::{Route, StubServer, TempWorkspace};
use http_client_core::{
    collection_runner::run_collection_file_mocked,
    http_file::parse_http_file,
    mock_server::start_mock_server,
    recording::{resolve_output_path, RecordRequest},
    runner::{execute_request_mocked, RequestContext},
};
use std::{collections::HashMap, path::Path, sync::Arc};

fn script(json: &str) -> Result<RecordRequest, String> {
    RecordRequest::from_json(json)
}

#[test]
fn accepts_every_documented_step() {
    let req = script(
        r#"{"steps":[
            {"action":"open_request","file":"users.http","index":1},
            {"action":"set_url","url":"{{baseUrl}}/users"},
            {"action":"set_body","body":"{}"},
            {"action":"select_tab","tab":"headers"},
            {"action":"send"},
            {"action":"run_collection","file":"users.http"},
            {"action":"set_theme","theme":"light"},
            {"action":"wait","ms":800}]}"#,
    )
    .unwrap();
    assert_eq!(req.steps.len(), 8);
    assert_eq!(req.fps(), 8);
}

#[test]
fn rejects_unknown_actions_and_names_them() {
    let err = script(r#"{"steps":[{"action":"eval_js","code":"1"}]}"#).unwrap_err();
    assert!(err.contains("eval_js"), "{err}");
}

#[test]
fn rejects_scripts_outside_the_limits() {
    for (json, expected) in [
        (r#"{"steps":[]}"#, "at least one step"),
        (r#"{"steps":[{"action":"send"}],"fps":60}"#, "fps"),
        (r#"{"steps":[{"action":"wait","ms":40000},{"action":"wait","ms":40000}]}"#, "60 seconds"),
        (r#"{"steps":[{"action":"select_tab","tab":"cookies"}]}"#, "cookies"),
        (r#"{"steps":[{"action":"set_theme","theme":"neon"}]}"#, "neon"),
    ] {
        let err = script(json).unwrap_err();
        assert!(err.contains(expected), "{json} -> {err}");
    }
}

#[test]
fn output_path_must_be_a_new_webp_file_in_an_existing_folder() {
    let ws = TempWorkspace::new("rec-out");
    let taken = ws.write("taken.webp", "x");
    let fresh = ws.root.join("fresh.webp");

    assert_eq!(resolve_output_path(Some(&fresh), &ws.root).unwrap(), fresh);
    assert!(resolve_output_path(Some(&taken), &ws.root).unwrap_err().contains("already exists"));
    assert!(resolve_output_path(Some(&ws.root.join("a.gif")), &ws.root).unwrap_err().contains(".webp"));
    assert!(resolve_output_path(Some(&ws.root.join("no/a.webp")), &ws.root).unwrap_err().contains("folder"));
    assert!(resolve_output_path(Some(Path::new("rel.webp")), &ws.root).unwrap_err().contains("absolute"));

    let auto = resolve_output_path(None, &ws.root).unwrap();
    assert_eq!(auto.parent().unwrap(), ws.root);
    assert_eq!(auto.extension().unwrap(), "webp");
}

fn real_server() -> Route {
    Arc::new(|_| (200, r#"{"real":true}"#.to_string()))
}

#[tokio::test]
async fn mocked_request_never_reaches_the_real_server() {
    let real = StubServer::start(real_server()).await;
    let ws = TempWorkspace::new("rec-mock");
    // The base URL carries a path prefix, and the route holds a variable segment.
    let http = "### Get user\nGET {{baseUrl}}/users/{{id}}?full={{id}}\n";
    ws.write("users.http", http);
    ws.write(
        "http-client.env.json",
        &format!(r#"{{"dev":{{"baseUrl":"{}/api/v1","id":"7"}}}}"#, real.base_url()),
    );
    let mock = start_mock_server(&ws.root, 0).await.unwrap();
    let origin = format!("http://127.0.0.1:{}", mock.port);
    let parsed = parse_http_file(http);
    let globals = HashMap::new();
    let ctx = RequestContext {
        workspace_root: Some(&ws.root),
        file_path: None,
        active_env: Some("dev"),
        globals: &globals,
    };

    let res = execute_request_mocked(&ctx, &parsed.file_vars, &[], &parsed.requests[0], &origin)
        .await
        .unwrap();
    assert_eq!(res.status, 200, "{}", res.body);
    assert!(res.body.contains("\"mock\": true"), "{}", res.body);

    let report = run_collection_file_mocked(&ws.root, "users.http", Some("dev"), &origin)
        .await
        .unwrap();
    assert_eq!((report.total, report.passed), (1, 1));
    assert!(real.recorded().is_empty());
}

#[tokio::test]
async fn mocked_run_blocks_what_the_mock_cannot_stand_in_for() {
    let token_server = StubServer::start(real_server()).await;
    let oauth = format!(
        "### OAuth\nGET https://api.example.com/me\nX-Auth-Type: OAuth2\nX-OAuth2-Token-Url: {}/token\nX-OAuth2-Client-Id: a\nX-OAuth2-Client-Secret: b\n",
        token_server.base_url()
    );
    let globals = HashMap::new();
    let ctx = RequestContext { workspace_root: None, file_path: None, active_env: None, globals: &globals };
    for text in ["### WS\nWEBSOCKET ws://127.0.0.1:9/feed\n", oauth.as_str()] {
        let parsed = parse_http_file(text);
        let err = execute_request_mocked(&ctx, &parsed.file_vars, &[], &parsed.requests[0], "http://127.0.0.1:9")
            .await
            .unwrap_err();
        assert!(err.contains("while recording"), "{err}");
    }
    assert!(token_server.recorded().is_empty());
}

#[cfg(unix)]
mod socket {
    use super::*;
    use http_client_core::recording::{request_recording, RecordReport};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    fn send_script() -> RecordRequest {
        script(r#"{"steps":[{"action":"send"}]}"#).unwrap()
    }

    #[tokio::test]
    async fn explains_how_to_enable_recording_when_the_app_is_not_listening() {
        let ws = TempWorkspace::new("rec-off");
        let err = request_recording(&ws.root.join("r.sock"), &send_script()).await.unwrap_err();
        assert!(err.contains("Settings"), "{err}");
    }

    #[tokio::test]
    async fn returns_the_report_or_the_apps_error() {
        let ws = TempWorkspace::new("rec-s");
        // Unix socket paths are capped near 104 bytes, so keep this one short.
        let path = std::env::temp_dir().join(format!("bh{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let report = RecordReport {
            output_path: ws.root.join("a.webp"),
            duration_ms: 1200,
            size_bytes: 42,
            frames: 3,
            completed: true,
            steps: vec![],
        };
        let ok_line = serde_json::json!({ "ok": report }).to_string();
        tokio::spawn(async move {
            for reply in [ok_line, r#"{"error":"busy"}"#.to_string()] {
                let (sock, _) = listener.accept().await.unwrap();
                let (r, mut w) = sock.into_split();
                let line = BufReader::new(r).lines().next_line().await.unwrap().unwrap();
                assert!(line.contains("\"send\""));
                w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
            }
        });
        let got = request_recording(&path, &send_script()).await.unwrap();
        assert_eq!((got.duration_ms, got.frames), (1200, 3));
        assert_eq!(request_recording(&path, &send_script()).await.unwrap_err(), "busy");
        let _ = std::fs::remove_file(&path);
    }
}
