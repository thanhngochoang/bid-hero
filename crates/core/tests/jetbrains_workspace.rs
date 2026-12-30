//! End to end: a workspace laid out like a JetBrains project (the `.http` file and its
//! `http-client.env.json` in a sub-folder) run against a local stub server.

mod common;

use common::{fixture, Route, StubServer, TempWorkspace};
use http_client_core::{
    collection_runner::run_collection_file,
    env::load_environments_for_file,
    http_file::parse_http_file,
    runner::{execute_request_in, RequestContext, Uploads},
};
use std::{collections::HashMap, sync::Arc};

fn api_stub() -> Route {
    Arc::new(|req| {
        let path = req.target.split('?').next().unwrap_or("");
        match (req.method.as_str(), path) {
            ("GET", "/api/v2/tenants") => (
                200,
                r#"{"items":[{"id":"tenant-42","name":"Acme"}]}"#.into(),
            ),
            ("POST", "/api/v2/tokens") => {
                // Fails unless the body is valid JSON with the tenant id filled in.
                match serde_json::from_str::<serde_json::Value>(&req.body) {
                    Ok(v) if v["tenantId"] == "tenant-42" => {
                        (201, r#"{"jwt":"jwt-for-tenant-42"}"#.into())
                    }
                    _ => (
                        400,
                        format!(r#"{{"error":"bad body","body":{:?}}}"#, req.body),
                    ),
                }
            }
            ("GET", "/api/Users") => (200, r#"{"Resources":[]}"#.into()),
            _ => (404, "{}".into()),
        }
    })
}

fn write_workspace(ws: &TempWorkspace, port: u16) {
    // Root env points somewhere useless: the env file next to the .http file must win.
    ws.write(
        "http-client.env.json",
        r#"{ "local": { "adminApi": "http://127.0.0.1:1", "api": "http://127.0.0.1:1" } }"#,
    );
    ws.write("Api.HttpTests/api.http", &fixture("jetbrains/api.http"));
    ws.write(
        "Api.HttpTests/http-client.env.json",
        &format!(
            r#"{{ "local": {{ "adminApi": "http://127.0.0.1:{port}", "api": "http://127.0.0.1:{port}" }} }}"#
        ),
    );
    ws.write(
        "Api.HttpTests/http-client.private.env.json",
        r#"{ "local": { "adminToken": "admin-secret" } }"#,
    );
}

#[test]
fn env_file_next_to_the_http_file_overrides_the_root_one() {
    let ws = TempWorkspace::new("env-near-file");
    write_workspace(&ws, 5555);

    let envs = load_environments_for_file(&ws.root, &ws.root.join("Api.HttpTests/api.http"));

    let local = envs.merged.get("local").expect("local env");
    assert_eq!(local["adminApi"], "http://127.0.0.1:5555");
    assert_eq!(local["adminToken"], "admin-secret");
    assert_eq!(envs.names, vec!["local".to_string()]);
}

#[test]
fn env_lookup_ignores_files_outside_the_workspace() {
    let ws = TempWorkspace::new("env-outside");
    ws.write("http-client.env.json", r#"{ "dev": { "a": "root" } }"#);

    let envs = load_environments_for_file(&ws.root, std::path::Path::new("/somewhere/else/x.http"));

    assert_eq!(envs.merged["dev"]["a"], "root");
}

#[tokio::test]
async fn collection_run_chains_globals_set_by_response_handlers() {
    let stub = StubServer::start(api_stub()).await;
    let ws = TempWorkspace::new("collection");
    write_workspace(&ws, stub.port);

    let report = run_collection_file(&ws.root, "Api.HttpTests/api.http", Some("local"))
        .await
        .expect("collection run");

    assert_eq!(report.total, 3);
    assert_eq!(report.failed, 0, "{report:#?}");

    let sent = stub.recorded();
    assert_eq!(sent.len(), 3);

    // 0: no handler text sent as a GET body, private env token used.
    assert_eq!(sent[0].body, "");
    assert_eq!(sent[0].header("authorization"), Some("Bearer admin-secret"));

    // 1: clean JSON body with the tenant id captured by request 0's handler.
    let body: serde_json::Value = serde_json::from_str(&sent[1].body).expect("valid JSON body");
    assert_eq!(body["tenantId"], "tenant-42");

    // 2: token captured by request 1's handler, full filter kept in the URL.
    assert_eq!(
        sent[2].header("authorization"),
        Some("Bearer jwt-for-tenant-42")
    );
    assert!(
        sent[2]
            .target
            .contains("filter=userName%20eq%20%22john.doe@example.com%22"),
        "target: {}",
        sent[2].target
    );

    // The handler's client.test results show up as assertions.
    let step0 = &report.steps[0];
    assert_eq!(step0.assertions.len(), 1);
    assert_eq!(step0.assertions[0].rule, "tenants returned");
    assert!(step0.assertions[0].passed);
    assert_eq!(
        step0.extracted_vars.get("tenantId").map(String::as_str),
        Some("tenant-42")
    );
}

#[tokio::test]
async fn failing_handler_test_fails_the_collection_step() {
    let stub = StubServer::start(Arc::new(|_| (200, r#"{"items":[]}"#.into()))).await;
    let ws = TempWorkspace::new("failing-handler");
    write_workspace(&ws, stub.port);

    let report = run_collection_file(&ws.root, "Api.HttpTests/api.http", Some("local"))
        .await
        .expect("collection run");

    let step0 = &report.steps[0];
    assert!(!step0.passed);
    assert!(step0
        .assertions
        .iter()
        .any(|a| !a.passed && a.detail.contains("no tenants visible")));
}

#[tokio::test]
async fn single_request_uses_globals_from_earlier_runs() {
    let stub = StubServer::start(api_stub()).await;
    let ws = TempWorkspace::new("single");
    write_workspace(&ws, stub.port);
    let file = ws.root.join("Api.HttpTests/api.http");
    let parsed = parse_http_file(&std::fs::read_to_string(&file).unwrap());
    let globals = HashMap::from([("apiToken".to_string(), "from-earlier".to_string())]);

    let ctx = RequestContext {
        workspace_root: Some(&ws.root),
        file_path: Some(&file),
        active_env: Some("local"),
        globals: &globals,
        uploads: &Uploads::Anywhere,
    };
    let res = execute_request_in(
        &ctx,
        &parsed.file_vars,
        &parsed.collection_auth,
        &parsed.requests[2],
    )
    .await
    .expect("execute");

    assert_eq!(res.status, 200);
    assert_eq!(
        stub.recorded()[0].header("authorization"),
        Some("Bearer from-earlier")
    );
}

#[tokio::test]
async fn single_request_returns_globals_and_logs_from_its_handler() {
    let stub = StubServer::start(api_stub()).await;
    let ws = TempWorkspace::new("single-handler");
    write_workspace(&ws, stub.port);
    let file = ws.root.join("Api.HttpTests/api.http");
    let parsed = parse_http_file(&std::fs::read_to_string(&file).unwrap());
    let globals = HashMap::new();

    let ctx = RequestContext {
        workspace_root: Some(&ws.root),
        file_path: Some(&file),
        active_env: Some("local"),
        globals: &globals,
        uploads: &Uploads::Anywhere,
    };
    let res = execute_request_in(
        &ctx,
        &parsed.file_vars,
        &parsed.collection_auth,
        &parsed.requests[0],
    )
    .await
    .expect("execute");

    assert_eq!(
        res.extracted_vars.get("tenantId").map(String::as_str),
        Some("tenant-42")
    );
    assert_eq!(res.logs, vec!["tenantId = tenant-42  (Acme)".to_string()]);
    assert!(
        res.assertions.iter().all(|a| a.passed),
        "{:?}",
        res.assertions
    );
}
