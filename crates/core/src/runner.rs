use crate::{
    auth::{build_digest_header, fetch_oauth2_client_credentials, sign_aws_sigv4},
    env::{interpolate, load_environments, load_environments_for_file, resolve_var_map},
    http_file::{ParsedRequest, RequestProtocol},
    mock_server::normalize_mock_path,
    script::run_response_handler,
    tests_engine::{evaluate_assertions, extract_variables, AssertionOutcome},
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path, time::{Duration, Instant}};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub status: u16,
    pub status_text: String,
    pub elapsed_ms: u128,
    pub size_bytes: usize,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub is_json: bool,
    #[serde(default)]
    pub assertions: Vec<AssertionOutcome>,
    /// Variables captured by `# @extract` rules and `client.global.set(...)` in a response handler.
    #[serde(default)]
    pub extracted_vars: HashMap<String, String>,
    /// Lines written by the response handler with `client.log(...)`.
    #[serde(default)]
    pub logs: Vec<String>,
}

/// Where a request runs: its workspace, the `.http` file it lives in (whose folder may hold
/// its own `http-client.env.json`), the selected environment, and session globals set by
/// earlier response handlers.
#[derive(Debug, Clone, Copy)]
pub struct RequestContext<'a> {
    pub workspace_root: Option<&'a Path>,
    pub file_path: Option<&'a Path>,
    pub active_env: Option<&'a str>,
    pub globals: &'a HashMap<String, String>,
}

/// Where requests go while the app is being recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordingRoute {
    /// The local mock server, e.g. `http://127.0.0.1:4567`.
    pub mock_origin: String,
    /// Exact host names whose requests are really sent. Everything else goes to the mock.
    pub live_hosts: Vec<String>,
}

/// Merge collection-level auth headers into a request when `req.inherit_auth` is enabled.
pub fn resolve_effective_headers(
    req: &ParsedRequest,
    collection_auth: &[(String, String)],
) -> Vec<(String, String)> {
    if !req.inherit_auth || collection_auth.is_empty() {
        return req.headers.clone();
    }
    let mut merged: Vec<(String, String)> = req
        .headers
        .iter()
        .filter(|(k, _)| {
            let lk = k.to_lowercase();
            lk != "authorization"
                && lk != "x-api-key"
                && !lk.starts_with("x-auth-")
                && !lk.starts_with("x-oauth2-")
                && !lk.starts_with("x-digest-")
                && !lk.starts_with("x-aws-")
        })
        .cloned()
        .collect();
    merged.extend(collection_auth.iter().cloned());
    merged
}

/// Execute a parsed request (REST, GraphQL, SSE, WebSocket, MQTT, or gRPC)
/// with environment + file variable interpolation, assertions, and variable extraction.
pub async fn execute_request(
    workspace_root: Option<&Path>,
    active_env: Option<&str>,
    file_vars: &HashMap<String, String>,
    collection_auth: &[(String, String)],
    req: &ParsedRequest,
) -> Result<ExecutionResult, String> {
    let globals = HashMap::new();
    let ctx = RequestContext {
        workspace_root,
        file_path: None,
        active_env,
        globals: &globals,
    };
    execute_request_in(&ctx, file_vars, collection_auth, req).await
}

/// Execute a request within `ctx`. Variables resolve in this order, later wins:
/// environment, file-level `@var`s, session globals (values captured at runtime). Afterwards the `# @assert` rules
/// and the JetBrains response handler run; values the handler stores with
/// `client.global.set` come back in `extracted_vars`.
pub async fn execute_request_in(
    ctx: &RequestContext<'_>,
    file_vars: &HashMap<String, String>,
    collection_auth: &[(String, String)],
    req: &ParsedRequest,
) -> Result<ExecutionResult, String> {
    execute(ctx, file_vars, collection_auth, req, None).await
}

async fn execute(
    ctx: &RequestContext<'_>,
    file_vars: &HashMap<String, String>,
    collection_auth: &[(String, String)],
    req: &ParsedRequest,
    route: Option<&RecordingRoute>,
) -> Result<ExecutionResult, String> {
    let envs = match (ctx.workspace_root, ctx.file_path) {
        (Some(root), Some(file)) => load_environments_for_file(root, file),
        (Some(root), None) => load_environments(root),
        _ => Default::default(),
    };
    let mut scoped_vars = file_vars.clone();
    scoped_vars.extend(ctx.globals.iter().map(|(k, v)| (k.clone(), v.clone())));
    let vars = resolve_var_map(&envs, ctx.active_env, &scoped_vars);

    let (url, delivery) = match route {
        Some(route) => route.resolve(&req.url, &vars),
        None => (interpolate(&req.url, &vars), Delivery::Normal),
    };
    let effective_headers = resolve_effective_headers(req, collection_auth);
    let headers: Vec<(String, String)> = effective_headers
        .iter()
        .map(|(k, v)| (interpolate(k, &vars), interpolate(v, &vars)))
        .collect();
    let body = req.body.as_ref().map(|b| interpolate(b, &vars));

    if route.is_some() {
        if !matches!(req.protocol, RequestProtocol::Http | RequestProtocol::GraphQL) {
            return Err("Only HTTP and GraphQL requests can run while recording".into());
        }
        let needs_token = headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("X-Auth-Type") && v.eq_ignore_ascii_case("OAuth2"))
            && !headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("X-OAuth2-Access-Token") && !v.trim().is_empty());
        if needs_token {
            return Err("Fetching an OAuth2 token is blocked while recording".into());
        }
    }

    let mut result = match req.protocol {
        RequestProtocol::WebSocket => run_websocket(&url, body.as_deref()).await,
        RequestProtocol::Sse => run_sse(&url, &headers).await,
        RequestProtocol::Mqtt => run_mqtt(&url, body.as_deref()).await,
        RequestProtocol::Grpc => run_grpc(&url, &headers, body.as_deref()).await,
        RequestProtocol::Http | RequestProtocol::GraphQL => {
            run_http(&req.method, &url, &headers, body.as_deref(), &req.protocol, delivery).await
        }
    }?;

    result.assertions = evaluate_assertions(&req.asserts, &result);
    result.extracted_vars = extract_variables(&req.extracts, &result);

    if let Some(script) = req.response_handler.as_deref().filter(|s| !s.trim().is_empty()) {
        let mut handler_globals = ctx.globals.clone();
        handler_globals.extend(result.extracted_vars.clone());
        let outcome = run_response_handler(script, &result, &handler_globals);
        result.assertions.extend(outcome.tests);
        result.extracted_vars.extend(outcome.globals);
        result.logs = outcome.logs;
    }
    Ok(result)
}

/// Like [`execute_request_in`], but for a recording: the request goes to the mock server unless
/// `route` lists its host as live, and redirects are not followed. Requests that could reach
/// anything else are refused.
pub async fn execute_request_recorded(
    ctx: &RequestContext<'_>,
    file_vars: &HashMap<String, String>,
    collection_auth: &[(String, String)],
    req: &ParsedRequest,
    route: &RecordingRoute,
) -> Result<ExecutionResult, String> {
    execute(ctx, file_vars, collection_auth, req, Some(route)).await
}

impl RecordingRoute {
    /// The URL to request, and how.
    fn resolve(&self, raw_url: &str, vars: &HashMap<String, String>) -> (String, Delivery) {
        let real = interpolate(raw_url, vars);
        // Compare the host the HTTP client will connect to, not the text of the URL.
        let is_live = reqwest::Url::parse(&real).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url
                    .host_str()
                    .is_some_and(|host| self.live_hosts.iter().any(|h| h.eq_ignore_ascii_case(host)))
        });
        if is_live {
            (real, Delivery::Live)
        } else {
            (mock_url(raw_url, vars, &self.mock_origin), Delivery::Mock)
        }
    }
}

/// How `run_http` sends a request.
#[derive(Clone, Copy, PartialEq)]
enum Delivery {
    /// Outside a recording.
    Normal,
    /// To a live host during a recording: no redirects, which could lead to another host.
    Live,
    /// To the local mock server: no redirects and no proxy.
    Mock,
}

/// The mock-server URL for a request. Built from the raw URL, as the mock's routes are, so a
/// path prefix inside `{{baseUrl}}` does not end up in the path.
fn mock_url(raw_url: &str, vars: &HashMap<String, String>, origin: &str) -> String {
    let query = raw_url.split_once('?').map(|(_, q)| format!("?{q}")).unwrap_or_default();
    let path_and_query = format!("{}{query}", normalize_mock_path(raw_url));
    format!("{origin}{}", interpolate(&path_and_query, vars))
}

async fn run_http(
    method_str: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    protocol: &RequestProtocol,
    delivery: Delivery,
) -> Result<ExecutionResult, String> {
    let mut client = reqwest::Client::builder().timeout(Duration::from_secs(30));
    if delivery != Delivery::Normal {
        client = client.redirect(reqwest::redirect::Policy::none());
    }
    if delivery == Delivery::Mock {
        // A mocked request must not leave the machine through a configured proxy.
        client = client.no_proxy();
    }
    let client = client.build().map_err(|e| e.to_string())?;
    let reply = send_http(&client, method_str, url, headers, body, protocol)
        .await
        .map_err(|e| e.to_string())?;
    Ok(reply.into_result())
}

/// A complete response.
pub(crate) struct HttpReply {
    pub status: reqwest::StatusCode,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// From sending the request until the whole body has arrived.
    pub elapsed: Duration,
}

/// Why there is no response.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SendError {
    /// The request could not be put together.
    #[error("{0}")]
    Request(String),
    #[error("{0}")]
    Transport(#[from] reqwest::Error),
}

impl From<String> for SendError {
    fn from(message: String) -> Self {
        Self::Request(message)
    }
}

/// Send one HTTP or GraphQL request with `client`. `headers` may hold the `X-Auth-*` settings.
pub(crate) async fn send_http(
    client: &reqwest::Client,
    method_str: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    protocol: &RequestProtocol,
) -> Result<HttpReply, SendError> {
    let method = reqwest::Method::from_bytes(method_str.as_bytes())
        .map_err(|e| format!("Invalid HTTP method '{method_str}': {e}"))?;

    let mut builder = client.request(method.clone(), url);
    let mut has_content_type = false;
    let mut multipart_boundary: Option<String> = None;

    let find_meta = |key: &str| -> Option<String> {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.clone())
    };
    let auth_type = find_meta("X-Auth-Type").unwrap_or_default();

    let mut clean_headers: Vec<(String, String)> = Vec::new();
    for (k, v) in headers {
        let lk = k.to_lowercase();
        if lk.starts_with("x-auth-")
            || lk.starts_with("x-oauth2-")
            || lk.starts_with("x-digest-")
            || lk.starts_with("x-aws-")
            || lk == "x-request-type"
        {
            continue;
        }
        if k.eq_ignore_ascii_case("Content-Type") {
            has_content_type = true;
            if let Some(b) = extract_boundary(v) {
                multipart_boundary = Some(b);
                continue;
            }
        }
        clean_headers.push((k.clone(), v.clone()));
    }

    // Apply advanced auth if configured
    if auth_type.eq_ignore_ascii_case("OAuth2") {
        let token_url = find_meta("X-OAuth2-Token-Url").unwrap_or_default();
        let client_id = find_meta("X-OAuth2-Client-Id").unwrap_or_default();
        let client_secret = find_meta("X-OAuth2-Client-Secret").unwrap_or_default();
        let scope = find_meta("X-OAuth2-Scope");
        let cached_token = find_meta("X-OAuth2-Access-Token").filter(|t| !t.trim().is_empty());

        let token = if let Some(t) = cached_token {
            t
        } else {
            fetch_oauth2_client_credentials(&token_url, &client_id, &client_secret, scope.as_deref())
                .await?
        };
        clean_headers.retain(|(k, _)| !k.eq_ignore_ascii_case("Authorization"));
        clean_headers.push(("Authorization".to_string(), format!("Bearer {token}")));
    } else if auth_type.eq_ignore_ascii_case("AWS-SigV4") {
        let access_key = find_meta("X-Aws-Access-Key").unwrap_or_default();
        let secret_key = find_meta("X-Aws-Secret-Key").unwrap_or_default();
        let region = find_meta("X-Aws-Region").unwrap_or_else(|| "us-east-1".to_string());
        let service = find_meta("X-Aws-Service").unwrap_or_else(|| "execute-api".to_string());
        let session_token = find_meta("X-Aws-Session-Token").filter(|s| !s.trim().is_empty());

        if let Some(st) = session_token {
            clean_headers.push(("X-Amz-Security-Token".to_string(), st));
        }

        let body_bytes = body.map(|b| b.as_bytes()).unwrap_or(b"");
        let (amz_date, payload_hash, auth_hdr) = sign_aws_sigv4(
            method_str,
            url,
            &clean_headers,
            body_bytes,
            &access_key,
            &secret_key,
            &region,
            &service,
            None,
        )?;
        clean_headers.push(("X-Amz-Date".to_string(), amz_date));
        clean_headers.push(("X-Amz-Content-Sha256".to_string(), payload_hash));
        clean_headers.push(("Authorization".to_string(), auth_hdr));
    }

    for (k, v) in &clean_headers {
        builder = builder.header(k, v);
    }

    if let Some(raw_body) = body {
        if let Some(boundary) = multipart_boundary {
            let form = build_multipart_form(raw_body, &boundary)?;
            builder = builder.multipart(form);
        } else if *protocol == RequestProtocol::GraphQL && !raw_body.trim_start().starts_with('{') {
            if !has_content_type {
                builder = builder.header("Content-Type", "application/json");
            }
            let payload = serde_json::json!({ "query": raw_body });
            builder = builder.body(payload.to_string());
        } else {
            if !has_content_type && raw_body.trim_start().starts_with('{') {
                builder = builder.header("Content-Type", "application/json");
            }
            builder = builder.body(raw_body.to_string());
        }
    }

    let started = Instant::now();
    let mut resp = builder.send().await?;

    // If Digest Auth is enabled and server responded 401 with WWW-Authenticate: Digest ..., compute challenge & retry
    if auth_type.eq_ignore_ascii_case("Digest") && resp.status().as_u16() == 401 {
        if let Some(www_auth) = resp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
        {
            if www_auth.to_lowercase().contains("digest") {
                let user = find_meta("X-Digest-Username").unwrap_or_default();
                let pass = find_meta("X-Digest-Password").unwrap_or_default();
                let parsed_url = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
                let uri = match parsed_url.query() {
                    Some(q) => format!("{}?{}", parsed_url.path(), q),
                    None => parsed_url.path().to_string(),
                };
                let digest_hdr = build_digest_header(
                    &www_auth,
                    method_str,
                    &uri,
                    &user,
                    &pass,
                    "00000001",
                    "bidhero01",
                )?;

                let mut retry = client.request(method, url);
                for (k, v) in &clean_headers {
                    retry = retry.header(k, v);
                }
                retry = retry.header("Authorization", digest_hdr);
                if let Some(raw_body) = body {
                    retry = retry.body(raw_body.to_string());
                }
                resp = retry.send().await?;
            }
        }
    }
    let status = resp.status();
    let headers = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let body = resp.bytes().await?.to_vec();
    Ok(HttpReply { status, headers, body, elapsed: started.elapsed() })
}

impl HttpReply {
    /// JSON bodies are formatted for reading.
    pub(crate) fn into_result(self) -> ExecutionResult {
        let raw_text = String::from_utf8_lossy(&self.body).to_string();
        let (body, is_json) = match serde_json::from_str::<serde_json::Value>(&raw_text) {
            Ok(json) => (serde_json::to_string_pretty(&json).unwrap_or(raw_text), true),
            Err(_) => (raw_text, false),
        };
        ExecutionResult {
            status: self.status.as_u16(),
            status_text: self.status.canonical_reason().unwrap_or("").to_string(),
            elapsed_ms: self.elapsed.as_millis(),
            size_bytes: self.body.len(),
            headers: self.headers,
            body,
            is_json,
            ..Default::default()
        }
    }
}

async fn run_websocket(url: &str, initial_msg: Option<&str>) -> Result<ExecutionResult, String> {
    let started = Instant::now();
    let (mut ws_stream, _) = connect_async(url)
        .await
        .map_err(|e| format!("WebSocket connect error: {e}"))?;

    if let Some(msg) = initial_msg {
        ws_stream
            .send(Message::Text(msg.to_string().into()))
            .await
            .map_err(|e| format!("WebSocket send error: {e}"))?;
    }

    let mut collected = Vec::new();
    let timeout = tokio::time::sleep(Duration::from_secs(3));
    tokio::pin!(timeout);

    loop {
        tokio::select! {
            _ = &mut timeout => break,
            next = ws_stream.next() => {
                match next {
                    Some(Ok(Message::Text(t))) => {
                        collected.push(t.to_string());
                        if initial_msg.is_some() {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(b))) => {
                        collected.push(format!("<binary {} bytes>", b.len()));
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => return Err(format!("WebSocket error: {e}")),
                    _ => {}
                }
            }
        }
    }

    let _ = ws_stream.close(None).await;
    let body = collected.join("\n");
    let size_bytes = body.len();

    Ok(ExecutionResult {
        status: 101,
        status_text: "WebSocket".to_string(),
        elapsed_ms: started.elapsed().as_millis(),
        size_bytes,
        headers: vec![],
        body,
        is_json: false,
        assertions: vec![],
        extracted_vars: HashMap::new(),
        logs: Vec::new(),
    })
}

async fn run_sse(url: &str, headers: &[(String, String)]) -> Result<ExecutionResult, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let mut builder = client.get(url).header("Accept", "text/event-stream");
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("Accept") {
            builder = builder.header(k, v);
        }
    }

    let started = Instant::now();
    let resp = builder.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let resp_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();

    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();
    let deadline = tokio::time::sleep(Duration::from_secs(4));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = &mut deadline => break,
            chunk = stream.next() => {
                match chunk {
                    Some(Ok(bytes)) => {
                        buffer.push_str(&String::from_utf8_lossy(&bytes));
                        if buffer.len() > 64 * 1024 {
                            break;
                        }
                    }
                    Some(Err(e)) => return Err(format!("SSE stream error: {e}")),
                    None => break,
                }
            }
        }
    }

    let size_bytes = buffer.len();
    Ok(ExecutionResult {
        status: status.as_u16(),
        status_text: "SSE Stream".to_string(),
        elapsed_ms: started.elapsed().as_millis(),
        size_bytes,
        headers: resp_headers,
        body: buffer,
        is_json: false,
        assertions: vec![],
        extracted_vars: HashMap::new(),
        logs: Vec::new(),
    })
}

async fn run_mqtt(url_str: &str, body: Option<&str>) -> Result<ExecutionResult, String> {
    let parsed = reqwest::Url::parse(url_str)
        .map_err(|e| format!("Invalid MQTT URL '{url_str}': {e}"))?;
    let host = parsed.host_str().ok_or("Missing MQTT host")?.to_string();
    let port = parsed.port().unwrap_or(1883);
    let topic = parsed.path().trim_start_matches('/').to_string();
    if topic.is_empty() {
        return Err("MQTT URL must include a topic path (e.g. mqtt://broker.hivemq.com:1883/test/topic)".into());
    }

    let started = Instant::now();
    let client_id = format!("bidhero-{}", std::process::id());
    let mut opts = rumqttc::MqttOptions::new(client_id, host, port);
    opts.set_keep_alive(Duration::from_secs(10));

    let (client, mut eventloop) = rumqttc::AsyncClient::new(opts, 16);
    client
        .subscribe(&topic, rumqttc::QoS::AtLeastOnce)
        .await
        .map_err(|e| format!("MQTT subscribe error: {e}"))?;

    if let Some(payload) = body {
        client
            .publish(&topic, rumqttc::QoS::AtLeastOnce, false, payload.as_bytes())
            .await
            .map_err(|e| format!("MQTT publish error: {e}"))?;
    }

    let mut logs = Vec::new();
    let deadline = tokio::time::sleep(Duration::from_secs(3));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = &mut deadline => break,
            ev = eventloop.poll() => {
                match ev {
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                        let msg = String::from_utf8_lossy(&p.payload);
                        logs.push(format!("[{}] {}", p.topic, msg));
                        if body.is_some() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(e) => return Err(format!("MQTT connection error: {e}")),
                }
            }
        }
    }

    let _ = client.disconnect().await;
    let out = if logs.is_empty() {
        format!("Connected to {url_str} (no messages received within 3s)")
    } else {
        logs.join("\n")
    };
    let size_bytes = out.len();

    Ok(ExecutionResult {
        status: 200,
        status_text: "MQTT".to_string(),
        elapsed_ms: started.elapsed().as_millis(),
        size_bytes,
        headers: vec![("Topic".into(), topic)],
        body: out,
        is_json: false,
        assertions: vec![],
        extracted_vars: HashMap::new(),
        logs: Vec::new(),
    })
}

async fn run_grpc(
    url_str: &str,
    headers: &[(String, String)],
    body: Option<&str>,
) -> Result<ExecutionResult, String> {
    let plaintext = url_str.starts_with("grpc://");
    let stripped = url_str
        .strip_prefix("grpc://")
        .or_else(|| url_str.strip_prefix("grpcs://"))
        .unwrap_or(url_str);

    let (host_port, method_path) = stripped
        .split_once('/')
        .ok_or("gRPC URL must be grpc://host:port/package.Service/Method")?;

    let started = Instant::now();
    let mut cmd = tokio::process::Command::new("grpcurl");
    if plaintext {
        cmd.arg("-plaintext");
    }
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    if let Some(payload) = body {
        cmd.arg("-d").arg(payload);
    }
    cmd.arg(host_port).arg(method_path);

    let output = cmd.output().await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "gRPC runner requires `grpcurl` in PATH (install via `brew install grpcurl` on macOS).".to_string()
        } else {
            format!("Failed to run grpcurl: {e}")
        }
    })?;

    let elapsed_ms = started.elapsed().as_millis();
    if output.status.success() {
        let out = String::from_utf8_lossy(&output.stdout).to_string();
        let is_json = serde_json::from_str::<serde_json::Value>(&out).is_ok();
        Ok(ExecutionResult {
            status: 200,
            status_text: "gRPC OK".to_string(),
            elapsed_ms,
            size_bytes: out.len(),
            headers: vec![],
            body: out,
            is_json,
            assertions: vec![],
            extracted_vars: HashMap::new(),
            logs: Vec::new(),
        })
    } else {
        Err(String::from_utf8_lossy(&output.stderr).to_string())
    }
}

fn extract_boundary(content_type: &str) -> Option<String> {
    if !content_type.to_lowercase().contains("multipart/form-data") {
        return None;
    }
    for part in content_type.split(';') {
        let trimmed = part.trim();
        if let Some(rest) = trimmed.strip_prefix("boundary=") {
            return Some(rest.trim_matches('"').to_string());
        }
    }
    None
}

#[derive(Debug, PartialEq)]
enum MultipartFieldValue {
    Text(String),
    FilePath(String),
}

fn parse_multipart_parts(raw_body: &str, boundary: &str) -> Vec<(String, MultipartFieldValue)> {
    let delimiter = format!("--{boundary}");
    let mut fields = Vec::new();

    for chunk in raw_body.split(&delimiter) {
        let chunk = chunk.trim();
        if chunk.is_empty() || chunk == "--" || chunk.starts_with("--") {
            continue;
        }
        let mut lines = chunk.lines();
        let mut field_name = None;
        let mut body_lines = Vec::new();
        let mut in_body = false;

        for line in lines.by_ref() {
            if !in_body {
                if line.trim().is_empty() {
                    in_body = true;
                    continue;
                }
                if let Some(idx) = line.find("name=\"") {
                    let rest = &line[idx + 6..];
                    if let Some(end) = rest.find('"') {
                        field_name = Some(rest[..end].to_string());
                    }
                }
            } else {
                body_lines.push(line);
            }
        }

        if let Some(name) = field_name {
            let val_str = body_lines.join("\n").trim().to_string();
            if let Some(path) = val_str.strip_prefix('<') {
                fields.push((name, MultipartFieldValue::FilePath(path.trim().to_string())));
            } else {
                fields.push((name, MultipartFieldValue::Text(val_str)));
            }
        }
    }

    fields
}

fn build_multipart_form(raw_body: &str, boundary: &str) -> Result<reqwest::multipart::Form, String> {
    let mut form = reqwest::multipart::Form::new();
    for (name, val) in parse_multipart_parts(raw_body, boundary) {
        match val {
            MultipartFieldValue::Text(txt) => {
                form = form.text(name, txt);
            }
            MultipartFieldValue::FilePath(path) => {
                let bytes = std::fs::read(&path)
                    .map_err(|e| format!("Không thể đọc file '{path}': {e}"))?;
                let file_name = std::path::Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "file".to_string());
                let part = reqwest::multipart::Part::bytes(bytes).file_name(file_name);
                form = form.part(name, part);
            }
        }
    }
    Ok(form)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multipart_text_and_file_parts() {
        let body = r#"--BidHeroBoundary
Content-Disposition: form-data; name="title"

Hello World
--BidHeroBoundary
Content-Disposition: form-data; name="avatar"; filename="pic.png"

< /tmp/pic.png
--BidHeroBoundary--"#;

        let parts = parse_multipart_parts(body, "BidHeroBoundary");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], ("title".into(), MultipartFieldValue::Text("Hello World".into())));
        assert_eq!(parts[1], ("avatar".into(), MultipartFieldValue::FilePath("/tmp/pic.png".into())));
    }
}
