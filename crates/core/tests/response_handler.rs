//! JetBrains-style `> {% ... %}` response handler scripts.

use http_client_core::{runner::ExecutionResult, script::run_response_handler};
use std::collections::HashMap;

fn json_response(status: u16, body: &str) -> ExecutionResult {
    ExecutionResult {
        status,
        status_text: "OK".into(),
        elapsed_ms: 5,
        size_bytes: body.len(),
        headers: vec![
            (
                "Content-Type".into(),
                "application/json; charset=utf-8".into(),
            ),
            ("X-Request-Id".into(), "req-1".into()),
        ],
        body: body.into(),
        is_json: true,
        ..Default::default()
    }
}

#[test]
fn passing_client_test_is_reported_as_passed() {
    let res = json_response(200, r#"{"items":[{"id":"t-1"}]}"#);

    let out = run_response_handler(
        r#"client.test("tenants returned", function () {
               client.assert(response.status === 200, "unexpected status " + response.status);
               client.assert(response.body.items.length > 0, "no tenants");
           });"#,
        &res,
        &HashMap::new(),
    );

    assert_eq!(out.tests.len(), 1);
    assert_eq!(out.tests[0].rule, "tenants returned");
    assert!(out.tests[0].passed, "{:?}", out.tests[0]);
}

#[test]
fn failing_client_assert_reports_its_message() {
    let res = json_response(401, "{}");

    let out = run_response_handler(
        r#"client.test("token created", function () {
               client.assert(response.status === 201, "unexpected status " + response.status);
           });"#,
        &res,
        &HashMap::new(),
    );

    assert_eq!(out.tests.len(), 1);
    assert!(!out.tests[0].passed);
    assert!(
        out.tests[0].detail.contains("unexpected status 401"),
        "detail: {}",
        out.tests[0].detail
    );
}

#[test]
fn client_global_set_returns_string_values() {
    let res = json_response(200, r#"{"jwt":"abc.def","n":42,"obj":{"a":1}}"#);

    let out = run_response_handler(
        r#"client.global.set("scimToken", response.body.jwt);
           client.global.set("count", response.body.n);
           client.global.set("obj", response.body.obj);"#,
        &res,
        &HashMap::new(),
    );

    assert_eq!(
        out.globals.get("scimToken").map(String::as_str),
        Some("abc.def")
    );
    assert_eq!(out.globals.get("count").map(String::as_str), Some("42"));
    assert_eq!(
        out.globals.get("obj").map(String::as_str),
        Some(r#"{"a":1}"#)
    );
    assert!(out.tests.is_empty(), "{:?}", out.tests);
}

#[test]
fn client_global_get_sees_existing_globals() {
    let res = json_response(200, "{}");
    let globals = HashMap::from([("tenantId".to_string(), "t-9".to_string())]);

    let out = run_response_handler(
        r#"client.global.set("copy", client.global.get("tenantId") + "!");"#,
        &res,
        &globals,
    );

    assert_eq!(out.globals.get("copy").map(String::as_str), Some("t-9!"));
}

#[test]
fn client_log_is_captured() {
    let res = json_response(200, r#"{"items":[{"id":"t-1","name":"Acme"}]}"#);

    let out = run_response_handler(
        r#"var t = response.body.items[0];
           client.log("tenantId = " + t.id + "  (" + t.name + ")");"#,
        &res,
        &HashMap::new(),
    );

    assert_eq!(out.logs, vec!["tenantId = t-1  (Acme)".to_string()]);
}

#[test]
fn response_headers_value_of_is_case_insensitive() {
    let res = json_response(200, "{}");

    let out = run_response_handler(
        r#"client.global.set("rid", response.headers.valueOf("x-request-id"));
           client.global.set("mime", response.contentType.mimeType);"#,
        &res,
        &HashMap::new(),
    );

    assert_eq!(out.globals.get("rid").map(String::as_str), Some("req-1"));
    assert_eq!(
        out.globals.get("mime").map(String::as_str),
        Some("application/json")
    );
}

#[test]
fn non_json_body_is_exposed_as_a_string() {
    let mut res = json_response(200, "plain text");
    res.is_json = false;
    res.headers = vec![("Content-Type".into(), "text/plain".into())];

    let out = run_response_handler(
        r#"client.global.set("len", response.body.length);"#,
        &res,
        &HashMap::new(),
    );

    assert_eq!(out.globals.get("len").map(String::as_str), Some("10"));
}

#[test]
fn uncaught_script_error_is_reported_as_a_failed_test() {
    let res = json_response(500, "{}");

    let out = run_response_handler(
        r#"client.global.set("tenantId", response.body.items[0].id);"#,
        &res,
        &HashMap::new(),
    );

    assert_eq!(out.tests.len(), 1);
    assert!(!out.tests[0].passed);
    assert_eq!(out.tests[0].rule, "response handler");
    assert!(out.globals.is_empty());
}

#[test]
fn syntax_error_is_reported_as_a_failed_test() {
    let res = json_response(200, "{}");

    let out = run_response_handler("client.log(", &res, &HashMap::new());

    assert_eq!(out.tests.len(), 1);
    assert!(!out.tests[0].passed);
}

#[test]
fn runaway_loop_is_stopped() {
    let res = json_response(200, "{}");

    let out = run_response_handler("while (true) {}", &res, &HashMap::new());

    assert_eq!(out.tests.len(), 1);
    assert!(!out.tests[0].passed);
}
