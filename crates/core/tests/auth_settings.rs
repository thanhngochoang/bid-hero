//! The `X-Auth-*` settings of a request stay on this computer, whatever the protocol.

mod common;

use common::{StubServer, TempWorkspace};
use http_client_core::{http_file::parse_http_file, runner::execute_request};
use std::{collections::HashMap, sync::Arc};

async fn send_sse(server: &StubServer, settings: &str) -> common::RecordedRequest {
    let text = format!("### Events\nSSE {}/events\nX-Request-Type: SSE\nX-Trace: 7\n{settings}", server.base_url());
    let parsed = parse_http_file(&text);
    let ws = TempWorkspace::new("sse-auth");
    let result = execute_request(Some(&ws.root), None, &HashMap::new(), &[], &parsed.requests[0]).await.unwrap();
    assert_eq!(result.status_text, "SSE Stream");
    let request = server.recorded().into_iter().find(|r| r.target == "/events").unwrap();
    assert_eq!(request.header("x-trace"), Some("7"));
    let sent = format!("{:?}", request.headers).to_lowercase();
    for name in ["x-auth-", "x-oauth2-", "x-digest-", "x-aws-", "x-request-type", "s3cret"] {
        assert!(!sent.contains(name), "{name} in {sent}");
    }
    request
}

#[tokio::test]
async fn an_event_stream_uses_the_settings_without_sending_them() {
    let start = || StubServer::start(Arc::new(|_| (200, r#"{"access_token":"abc"}"#.to_string())));

    let server = start().await;
    let oauth = format!(
        "X-Auth-Type: OAuth2\nX-OAuth2-Token-Url: {}/token\nX-OAuth2-Client-Id: me\nX-OAuth2-Client-Secret: s3cret\n",
        server.base_url()
    );
    assert_eq!(send_sse(&server, &oauth).await.header("authorization"), Some("Bearer abc"));

    let server = start().await;
    let aws = "X-Auth-Type: AWS-SigV4\nX-Aws-Access-Key: AKID\nX-Aws-Secret-Key: s3cret\n";
    let request = send_sse(&server, aws).await;
    assert!(request.header("authorization").unwrap().starts_with("AWS4-HMAC-SHA256 "));

    let server = start().await;
    let digest = "X-Auth-Type: Digest\nX-Digest-Username: me\nX-Digest-Password: s3cret\n";
    assert_eq!(send_sse(&server, digest).await.header("authorization"), None);
}
