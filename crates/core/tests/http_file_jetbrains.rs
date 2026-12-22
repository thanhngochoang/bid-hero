//! Parser / serializer compatibility with JetBrains HTTP Client files.

mod common;

use http_client_core::http_file::{parse_http_file, serialize_http_file};

#[test]
fn request_line_keeps_spaces_in_the_url() {
    let parsed = parse_http_file(
        "### Filter\nGET {{api}}/Users?filter=userName eq \"john@example.com\"\nAccept: application/json\n",
    );

    assert_eq!(
        parsed.requests[0].url,
        "{{api}}/Users?filter=userName eq \"john@example.com\""
    );
}

#[test]
fn request_line_drops_trailing_http_version() {
    let parsed = parse_http_file("GET https://example.com/a b HTTP/1.1\n");

    assert_eq!(parsed.requests[0].method, "GET");
    assert_eq!(parsed.requests[0].url, "https://example.com/a b");
}

#[test]
fn response_handler_after_body_is_not_part_of_the_body() {
    let parsed = parse_http_file(
        r#"### Create
POST {{api}}/tokens
Content-Type: application/json

{ "a": 1 }

> {%
    client.global.set("token", response.body.jwt);
%}
"#,
    );
    let req = &parsed.requests[0];

    assert_eq!(req.body.as_deref(), Some(r#"{ "a": 1 }"#));
    assert_eq!(
        req.response_handler.as_deref().map(str::trim),
        Some(r#"client.global.set("token", response.body.jwt);"#)
    );
}

#[test]
fn response_handler_without_body_leaves_body_empty() {
    let parsed = parse_http_file(
        "GET {{api}}/tenants\nAuthorization: Bearer x\n\n> {%\n  client.log(response.status);\n%}\n",
    );
    let req = &parsed.requests[0];

    assert_eq!(req.body, None);
    assert_eq!(
        req.response_handler.as_deref().map(str::trim),
        Some("client.log(response.status);")
    );
}

#[test]
fn single_line_response_handler_is_recognised() {
    let parsed = parse_http_file("GET {{api}}/ping\n\n> {% client.global.set(\"x\", \"1\"); %}\n");

    assert_eq!(parsed.requests[0].body, None);
    assert_eq!(
        parsed.requests[0]
            .response_handler
            .as_deref()
            .map(str::trim),
        Some("client.global.set(\"x\", \"1\");")
    );
}

#[test]
fn serialize_round_trips_response_handler() {
    let src = "### Create\nPOST {{api}}/tokens\nContent-Type: application/json\n\n{\"a\":1}\n\n> {%\n    client.global.set(\"t\", response.body.jwt);\n%}\n";
    let parsed = parse_http_file(src);

    let reparsed = parse_http_file(&serialize_http_file(&parsed));

    assert_eq!(reparsed.requests[0].body, parsed.requests[0].body);
    assert_eq!(
        reparsed.requests[0].response_handler,
        parsed.requests[0].response_handler
    );
}

#[test]
fn serialize_keeps_comments_inside_a_request_block() {
    let src = "### 4c. Move user\n# Requires a second company named 'acme-branch'.\nPATCH {{api}}/Users/1\n";
    let parsed = parse_http_file(src);

    let out = serialize_http_file(&parsed);

    assert!(
        out.contains("# Requires a second company named 'acme-branch'."),
        "comment was dropped:\n{out}"
    );
}

#[test]
fn serialize_keeps_comment_only_blocks() {
    let src = "### Sample API\n# Pick the `local` environment.\n\n###\n# 0. Resolve the tenant\n\nGET {{api}}/tenants\n";
    let parsed = parse_http_file(src);

    let out = serialize_http_file(&parsed);

    assert_eq!(parse_http_file(&out).requests.len(), 1);
    assert!(
        out.contains("Pick the `local` environment."),
        "preamble dropped:\n{out}"
    );
    assert!(
        out.contains("0. Resolve the tenant"),
        "banner dropped:\n{out}"
    );
}

#[test]
fn jetbrains_fixture_parses_into_three_clean_requests() {
    let parsed = parse_http_file(&common::fixture("jetbrains/api.http"));

    assert_eq!(parsed.requests.len(), 3);
    for req in &parsed.requests {
        let body = req.body.clone().unwrap_or_default();
        assert!(
            !body.contains("{%"),
            "handler leaked into body of {}: {body}",
            req.name
        );
        assert!(
            !body.contains("client."),
            "handler leaked into body of {}: {body}",
            req.name
        );
    }
    assert!(parsed.requests[0].response_handler.is_some());
    assert!(parsed.requests[1].response_handler.is_some());
    assert!(parsed.requests[2].response_handler.is_none());
    assert_eq!(
        parsed.requests[2].url,
        "{{api}}/api/Users?filter=userName eq \"john.doe@example.com\""
    );
}

#[test]
fn jetbrains_fixture_survives_a_save_without_losing_requests_or_handlers() {
    let parsed = parse_http_file(&common::fixture("jetbrains/api.http"));

    let reparsed = parse_http_file(&serialize_http_file(&parsed));

    assert_eq!(reparsed.requests.len(), parsed.requests.len());
    for (a, b) in parsed.requests.iter().zip(reparsed.requests.iter()) {
        assert_eq!(a.method, b.method);
        assert_eq!(a.url, b.url);
        assert_eq!(a.headers, b.headers);
        assert_eq!(a.body, b.body);
        assert_eq!(a.response_handler, b.response_handler);
    }
}
