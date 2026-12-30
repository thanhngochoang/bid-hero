//! App recording: script validation, output path rules, the local socket client, and the
//! guarantee that a recorded request only ever reaches the local mock server.

mod common;

use common::{Route, StubServer, TempWorkspace};
use http_client_core::{
    collection_runner::run_collection_file_recorded,
    env::private_values,
    http_file::parse_http_file,
    mock_server::start_mock_server,
    recording::{ensure_writable, resolve_output_path, resolve_workspace, RecordRequest},
    runner::{execute_request_recorded, ExecutionResult, RecordingRoute, RequestContext, Uploads},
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
            {"action":"click","code":"env.menu"},
            {"action":"menu","code":"tree.toggle:users.http"},
            {"action":"type","code":"req.name","text":"Demo"},
            {"action":"wait","ms":800}]}"#,
    )
    .unwrap();
    assert_eq!(req.steps.len(), 11);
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

fn route(mock_origin: &str, live_hosts: &[&str]) -> RecordingRoute {
    RecordingRoute {
        mock_origin: mock_origin.to_string(),
        live_hosts: live_hosts.iter().map(|h| h.to_string()).collect(),
    }
}

/// Send one `GET <url>` the way a recording does.
async fn send(url: &str, route: &RecordingRoute) -> Result<ExecutionResult, String> {
    let parsed = parse_http_file(&format!("### T\nGET {url}\n"));
    let globals = HashMap::new();
    let ctx = RequestContext { workspace_root: None, file_path: None, active_env: None, globals: &globals, uploads: &Uploads::Anywhere };
    execute_request_recorded(&ctx, &parsed.file_vars, &[], &parsed.requests[0], route).await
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
        uploads: &Uploads::Anywhere,
    };

    let res = execute_request_recorded(&ctx, &parsed.file_vars, &[], &parsed.requests[0], &route(&origin, &[]))
        .await
        .unwrap();
    assert_eq!(res.status, 200, "{}", res.body);
    assert!(res.body.contains("\"mock\": true"), "{}", res.body);

    let report = run_collection_file_recorded(&ws.root, "users.http", Some("dev"), &route(&origin, &[]))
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
    let ctx = RequestContext { workspace_root: None, file_path: None, active_env: None, globals: &globals, uploads: &Uploads::Anywhere };
    // Only the first of two settings counts when the request is sent.
    let twice = format!("{}X-OAuth2-Access-Token:\nX-OAuth2-Access-Token: abc\n", oauth);
    for text in ["### WS\nWEBSOCKET ws://127.0.0.1:9/feed\n", oauth.as_str(), twice.as_str()] {
        let parsed = parse_http_file(text);
        // Listing the hosts as live does not lift the block.
        for hosts in [&[][..], &["127.0.0.1", "api.example.com"][..]] {
            let route = route("http://127.0.0.1:9", hosts);
            let err = execute_request_recorded(&ctx, &parsed.file_vars, &[], &parsed.requests[0], &route)
                .await
                .unwrap_err();
            assert!(err.contains("while recording"), "{err}");
        }
    }
    assert!(token_server.recorded().is_empty());
}

#[test]
fn live_hosts_accepts_only_plain_host_names() {
    let with = |host: &str| {
        let hosts = serde_json::json!([host]);
        script(&format!(r#"{{"steps":[{{"action":"send"}}],"live_hosts":{hosts}}}"#))
    };
    for host in ["api.example.com", "API.Example.com", "localhost", "127.0.0.1", "my-api_2.internal"] {
        assert_eq!(with(host).unwrap().live_hosts, [host.to_lowercase()]);
    }
    for host in [
        "", " ", "https://api.example.com", "api.example.com:443", "api.example.com/v1", "*.example.com",
        "*", "user@api.example.com", "api..example.com", ".example.com", "api.example.com.", "a b.com",
        "[::1]", "api.example.com?x", "bücher.example", "-a.example.com",
    ] {
        let err = with(host).unwrap_err();
        assert!(err.contains("live_hosts") && err.contains(&format!("'{host}'")), "{host} -> {err}");
    }
    assert!(script(r#"{"steps":[{"action":"send"}]}"#).unwrap().live_hosts.is_empty());
}

#[test]
fn live_hosts_are_refused_by_name_when_the_setting_is_off() {
    let live = script(r#"{"steps":[{"action":"send"}],"live_hosts":["a.example.com","b.example.com"]}"#).unwrap();
    let err = live.require_live_allowed(false).unwrap_err();
    assert!(err.contains("a.example.com, b.example.com"), "{err}");
    assert!(err.contains("Allow live requests while recording"), "{err}");
    assert!(live.require_live_allowed(true).is_ok());

    let mocked = script(r#"{"steps":[{"action":"send"}],"live_hosts":[]}"#).unwrap();
    assert!(mocked.require_live_allowed(false).is_ok());
}

#[tokio::test]
async fn only_the_listed_hosts_are_really_called() {
    let real = StubServer::start(real_server()).await;
    let mock = StubServer::start(Arc::new(|_| (200, r#"{"mock":true}"#.to_string()))).await;
    let (port, origin) = (real.port, mock.base_url());

    let live = route(&origin, &["localhost"]);
    for url in [format!("http://localhost:{port}/a"), format!("http://LOCALHOST:{port}/b")] {
        assert!(send(&url, &live).await.unwrap().body.contains("real"), "{url}");
    }
    assert_eq!(real.recorded().len(), 2);

    // Same server or a look-alike name, but not the listed host.
    for url in [
        format!("http://127.0.0.1:{port}/a"),
        format!("http://localhost@127.0.0.1:{port}/a"),
        format!("http://localhost.example.com:{port}/a"),
        format!("http://notlocalhost:{port}/a"),
        format!("http://127.0.0.1:{port}/localhost?u=http://localhost"),
        "{{unknown}}/a".to_string(),
    ] {
        assert!(send(&url, &live).await.unwrap().body.contains("mock"), "{url}");
    }
    assert_eq!(real.recorded().len(), 2);
}

#[tokio::test]
async fn a_collection_run_sends_only_listed_hosts_live() {
    let real = StubServer::start(real_server()).await;
    let ws = TempWorkspace::new("rec-live");
    let port = real.port;
    ws.write("mix.http", &format!("### Live\nGET http://localhost:{port}/live\n\n### Mocked\nGET http://127.0.0.1:{port}/mocked\n"));
    let mock = start_mock_server(&ws.root, 0).await.unwrap();
    let route = route(&format!("http://127.0.0.1:{}", mock.port), &["localhost"]);

    let report = run_collection_file_recorded(&ws.root, "mix.http", None, &route).await.unwrap();
    assert_eq!((report.total, report.passed), (2, 2));
    let targets: Vec<_> = real.recorded().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/live"]);
}

#[tokio::test]
async fn redirects_are_shown_but_not_followed() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let destination = StubServer::start(real_server()).await;
    let location = format!("{}/next", destination.base_url());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0u8; 4096]).await;
            let reply = format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });

    // Once as a live host, once standing in for the mock.
    for route in [route("http://127.0.0.1:9", &["127.0.0.1"]), route(&origin, &[])] {
        let res = send(&format!("{origin}/start"), &route).await.unwrap();
        assert_eq!(res.status, 302);
    }
    assert!(destination.recorded().is_empty());
}

#[test]
fn private_values_are_collected_from_every_folder() {
    let ws = TempWorkspace::new("rec-private");
    ws.write("http-client.env.json", r#"{"dev":{"baseUrl":"http://shared"}}"#);
    ws.write("http-client.private.env.json", r#"{"dev":{"token":"root-secret","pin":1234,"on":true,"empty":" "}}"#);
    ws.write(
        "api/http-client.private.env.json",
        r#"{"dev":{"Security":{"Auth":{"x":{"Client Secret":"nested-secret"}}},"keys":["k-one"]}}"#,
    );
    let mut values = private_values(&ws.root).unwrap();
    values.sort();
    assert_eq!(values, ["1234", "k-one", "nested-secret", "root-secret"]);

    // Unreadable secrets cannot be masked, so this must not pass silently.
    ws.write("bad/http-client.private.env.json", "{ not json");
    assert!(private_values(&ws.root).unwrap_err().contains("bad"));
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
            live_hosts: vec!["api.example.com".into()],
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
        assert_eq!(got.live_hosts, ["api.example.com"]);
        assert_eq!(request_recording(&path, &send_script()).await.unwrap_err(), "busy");
        let _ = std::fs::remove_file(&path);
    }
}

#[tokio::test]
async fn a_writable_folder_is_used_without_asking_and_left_empty() {
    let ws = TempWorkspace::new("write");
    let path = ws.root.join("clip.webp");
    let got = ensure_writable(&path, |_| async { panic!("nothing to ask") }).await.unwrap();
    assert_eq!(got, path);
    assert!(!path.exists());
}

#[cfg(unix)]
mod denied_folder {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

    fn locked(ws: &TempWorkspace, mode: u32) -> PathBuf {
        let dir = ws.root.join("locked");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
        dir
    }

    fn unlock(dir: &Path) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[tokio::test]
    async fn allowing_the_same_folder_keeps_the_path() {
        let ws = TempWorkspace::new("write");
        let dir = locked(&ws, 0o500);
        let got = ensure_writable(&dir.join("clip.webp"), |asked| async move {
            unlock(&asked);
            Some(asked)
        })
        .await;
        assert_eq!(got.unwrap(), dir.join("clip.webp"));
    }

    #[tokio::test]
    async fn picking_another_folder_saves_there_under_the_same_name() {
        let ws = TempWorkspace::new("write");
        let dir = locked(&ws, 0o500);
        let other = ws.root.clone();
        let got = ensure_writable(&dir.join("clip.webp"), |_| async { Some(other) }).await;
        unlock(&dir);
        assert_eq!(got.unwrap(), ws.root.join("clip.webp"));
    }

    #[tokio::test]
    async fn a_file_already_in_the_picked_folder_is_not_replaced() {
        let ws = TempWorkspace::new("write");
        let dir = locked(&ws, 0o500);
        fs::write(ws.root.join("clip.webp"), "mine").unwrap();
        let other = ws.root.clone();
        let got = ensure_writable(&dir.join("clip.webp"), |_| async { Some(other) }).await;
        unlock(&dir);
        assert!(got.unwrap_err().contains("already exists"));
        assert_eq!(fs::read_to_string(ws.root.join("clip.webp")).unwrap(), "mine");
    }

    #[tokio::test]
    async fn cancelling_or_staying_locked_is_an_error_naming_the_folder() {
        let ws = TempWorkspace::new("write");
        let dir = locked(&ws, 0o500);
        let path = dir.join("clip.webp");
        let cancelled = ensure_writable(&path, |_| async { None }).await.unwrap_err();
        let still_locked = ensure_writable(&path, |d| async { Some(d) }).await.unwrap_err();
        unlock(&dir);
        for error in [cancelled, still_locked] {
            assert!(error.contains("not allowed to save in") && error.contains("locked"), "{error}");
        }
    }

    /// macOS can refuse even to look inside a folder the user has not allowed.
    #[test]
    fn a_folder_that_cannot_be_seen_is_not_reported_as_missing() {
        let ws = TempWorkspace::new("write");
        let dir = locked(&ws, 0o000);
        let path = dir.join("sub/clip.webp");
        let got = resolve_output_path(Some(&path), &ws.root);
        unlock(&dir);
        assert_eq!(got.unwrap(), path);
    }
}

#[test]
fn a_script_can_name_an_absolute_workspace() {
    let with = |path: &str| {
        script(&format!(r#"{{"workspace":"{path}","steps":[{{"action":"send"}}]}}"#))
    };
    assert_eq!(with("/work/api").unwrap().workspace.unwrap(), Path::new("/work/api"));
    assert!(with("api").unwrap_err().contains("absolute"));
    assert!(with(r"/work/api\nSafe").unwrap_err().contains("absolute"));
    assert!(script(r#"{"steps":[{"action":"send"}]}"#).unwrap().workspace.is_none());
}

#[test]
fn the_workspace_to_open_must_be_an_existing_folder() {
    let ws = TempWorkspace::new("open");
    let file = ws.write("users.http", "");
    assert_eq!(resolve_workspace(&ws.root).unwrap(), ws.root.canonicalize().unwrap());
    assert!(resolve_workspace(&file).unwrap_err().contains("not a folder"));
    assert!(resolve_workspace(&ws.root.join("no")).unwrap_err().contains("Cannot open"));
}

#[cfg(unix)]
#[test]
fn a_symlink_to_a_workspace_resolves_to_the_real_folder() {
    let ws = TempWorkspace::new("link");
    std::fs::create_dir(ws.root.join("real")).unwrap();
    std::os::unix::fs::symlink(ws.root.join("real"), ws.root.join("link")).unwrap();
    let real = ws.root.join("real").canonicalize().unwrap();
    assert_eq!(resolve_workspace(&ws.root.join("link")).unwrap(), real);
}
