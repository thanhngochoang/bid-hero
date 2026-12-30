use crate::tests_engine::parse_test_directives;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum RequestProtocol {
    Http,
    GraphQL,
    WebSocket,
    Sse,
    Grpc,
    Mqtt,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedRequest {
    pub index: usize,
    pub name: String,
    pub method: String,
    pub url: String,
    pub protocol: RequestProtocol,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub start_line: usize,
    #[serde(default)]
    pub asserts: Vec<String>,
    #[serde(default)]
    pub extracts: Vec<(String, String)>,
    #[serde(default)]
    pub inherit_auth: bool,
    /// JetBrains response handler script: the JavaScript between `> {%` and `%}`.
    #[serde(default)]
    pub response_handler: Option<String>,
    /// Comment lines that precede the request line, kept so a save does not drop them.
    #[serde(default)]
    pub comments: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedHttpFile {
    pub file_vars: HashMap<String, String>,
    #[serde(default)]
    pub collection_auth: Vec<(String, String)>,
    /// `# @load name = value` settings, as written.
    #[serde(default)]
    pub load: Vec<(String, String)>,
    pub requests: Vec<ParsedRequest>,
}

/// Parse a `.http` or `.http.tmp` document into file-level variables and individual request blocks.
pub fn parse_http_file(content: &str) -> ParsedHttpFile {
    let mut file_vars = HashMap::new();
    let mut collection_auth: Vec<(String, String)> = Vec::new();
    let mut load = Vec::new();
    let mut requests = Vec::new();

    let lines: Vec<&str> = content.lines().collect();
    let mut blocks: Vec<(usize, String, Vec<&str>)> = Vec::new();

    let mut current_title = String::new();
    let mut current_start = 0usize;
    let mut current_lines: Vec<&str> = Vec::new();
    let mut in_request_block = false;

    for (idx, &line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("###") {
            if in_request_block && !current_lines.is_empty() {
                blocks.push((current_start, current_title.clone(), current_lines.clone()));
                current_lines.clear();
            }
            current_title = trimmed.trim_start_matches('#').trim().to_string();
            current_start = idx + 1;
            in_request_block = true;
            continue;
        }

        if !in_request_block {
            if let Some(rest) = trimmed.strip_prefix("# @collection-auth ") {
                if let Some((k, v)) = rest.split_once(':') {
                    collection_auth.push((k.trim().to_string(), v.trim().to_string()));
                    continue;
                }
            }
            if let Some(rest) = trimmed.strip_prefix("# @load ") {
                let (k, v) = rest.split_once('=').unwrap_or((rest, ""));
                load.push((k.trim().to_string(), v.trim().to_string()));
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix('@') {
                if let Some((k, v)) = rest.split_once('=') {
                    file_vars.insert(k.trim().to_string(), v.trim().to_string());
                    continue;
                }
            }
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            in_request_block = true;
            current_start = idx;
        }

        current_lines.push(line);
    }

    if !current_lines.is_empty() {
        blocks.push((current_start, current_title, current_lines));
    }

    // Comment-only blocks (a file preamble, a `####` banner) have no request of their own:
    // carry their text onto the next request so saving the file does not drop it.
    let mut pending_comments: Vec<String> = Vec::new();
    for (start_line, title, block_lines) in blocks {
        match parse_block(requests.len(), start_line, title.clone(), &block_lines, &mut file_vars) {
            Some(mut req) => {
                if !pending_comments.is_empty() {
                    pending_comments.append(&mut req.comments);
                    req.comments = std::mem::take(&mut pending_comments);
                }
                requests.push(req);
            }
            None => {
                if !title.is_empty() {
                    pending_comments.push(format!("# {title}"));
                }
                pending_comments.extend(leading_comments(&block_lines));
            }
        }
    }

    ParsedHttpFile {
        file_vars,
        collection_auth,
        load,
        requests,
    }
}

/// Serialize a `ParsedHttpFile` back into clean `.http` text format.
pub fn serialize_http_file(file: &ParsedHttpFile) -> String {
    let mut out = String::new();

    if !file.file_vars.is_empty() || !file.collection_auth.is_empty() || !file.load.is_empty() {
        let mut keys: Vec<&String> = file.file_vars.keys().collect();
        keys.sort();
        for k in keys {
            if let Some(v) = file.file_vars.get(k) {
                out.push_str(&format!("@{k} = {v}\n"));
            }
        }
        for (k, v) in &file.collection_auth {
            out.push_str(&format!("# @collection-auth {k}: {v}\n"));
        }
        for (k, v) in &file.load {
            out.push_str(&format!("# @load {k} = {v}\n"));
        }
        out.push('\n');
    }

    for (idx, req) in file.requests.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let title = if req.name.trim().is_empty() {
            format!("{} {}", req.method, req.url)
        } else {
            req.name.clone()
        };
        out.push_str(&format!("### {title}\n"));
        for comment in &req.comments {
            out.push_str(comment);
            out.push('\n');
        }
        out.push_str(&format!("{} {}\n", req.method, req.url));

        for (k, v) in &req.headers {
            out.push_str(&format!("{k}: {v}\n"));
        }

        if req.inherit_auth {
            out.push_str("# @auth inherit\n");
        }
        for rule in &req.asserts {
            out.push_str(&format!("# @assert {rule}\n"));
        }
        for (var, expr) in &req.extracts {
            out.push_str(&format!("# @extract {var} = {expr}\n"));
        }

        if let Some(body) = &req.body {
            let trimmed = body.trim();
            if !trimmed.is_empty() {
                out.push('\n');
                out.push_str(trimmed);
                out.push('\n');
            }
        }

        if let Some(handler) = &req.response_handler {
            out.push_str(&format!("\n> {{%\n{handler}\n%}}\n"));
        }
    }

    out
}

fn is_test_directive(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    ["# @assert ", "// @assert ", "# @extract ", "// @extract "]
        .iter()
        .any(|p| lower.starts_with(p))
        || lower == "# @auth inherit"
}

fn is_comment(trimmed: &str) -> bool {
    trimmed.starts_with('#') || trimmed.starts_with("//")
}

/// Comment lines at the top of a block, before its request line. Test directives are
/// left out: they are stored and written back separately.
fn leading_comments(lines: &[&str]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.trim())
        .take_while(|t| t.is_empty() || is_comment(t) || (t.starts_with('@') && t.contains('=')))
        .filter(|t| is_comment(t) && !is_test_directive(t))
        .map(str::to_string)
        .collect()
}

/// Split a request line `METHOD URL [HTTP/x.y]` into method and URL. The URL may contain
/// spaces (`?filter=userName eq "x"`); a line without a method is a GET.
fn parse_request_line(trimmed: &str) -> (String, String) {
    let without_version = match trimmed.rsplit_once(char::is_whitespace) {
        Some((rest, last)) if last.to_ascii_uppercase().starts_with("HTTP/") => rest.trim_end(),
        _ => trimmed,
    };
    match without_version.split_once(char::is_whitespace) {
        Some((first, rest)) if first.chars().all(|c| c.is_ascii_alphabetic()) => {
            (first.to_uppercase(), rest.trim().to_string())
        }
        _ => ("GET".to_string(), without_version.to_string()),
    }
}

/// Split the lines after the headers into the request body and an optional
/// `> {% ... %}` response handler. `<> previous-response` reference lines are dropped.
fn split_body_and_handler(lines: &[&str]) -> (Vec<String>, Option<String>) {
    let mut body = Vec::new();
    let mut handler: Option<String> = None;
    let mut iter = lines.iter();

    while let Some(line) = iter.next() {
        let trimmed = line.trim();
        if trimmed.starts_with("<> ") {
            continue;
        }
        let Some(after_open) = trimmed
            .strip_prefix('>')
            .map(str::trim_start)
            .and_then(|r| r.strip_prefix("{%"))
        else {
            body.push(line.to_string());
            continue;
        };

        let mut script = String::new();
        if let Some((inner, _)) = after_open.split_once("%}") {
            script.push_str(inner);
        } else {
            script.push_str(after_open);
            for next in iter.by_ref() {
                script.push('\n');
                if let Some((inner, _)) = next.split_once("%}") {
                    script.push_str(inner);
                    break;
                }
                script.push_str(next);
            }
        }
        let cleaned = script.trim_matches(|c| c == '\n' || c == '\r').trim_end().to_string();
        if !cleaned.trim().is_empty() {
            handler = Some(cleaned);
        }
    }

    (body, handler)
}

fn parse_block(
    index: usize,
    start_line: usize,
    title: String,
    lines: &[&str],
    file_vars: &mut HashMap<String, String>,
) -> Option<ParsedRequest> {
    let block_raw = lines.join("\n");
    let (asserts, extracts) = parse_test_directives(&block_raw);
    let inherit_auth = lines
        .iter()
        .any(|l| l.trim().eq_ignore_ascii_case("# @auth inherit"));

    let mut iter = lines.iter().peekable();
    let mut method = String::new();
    let mut url = String::new();

    // Skip leading comments / blank lines / block-level @var declarations
    while let Some(&&line) = iter.peek() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            iter.next();
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('@') {
            if let Some((k, v)) = rest.split_once('=') {
                file_vars.insert(k.trim().to_string(), v.trim().to_string());
                iter.next();
                continue;
            }
        }
        // Request line: METHOD URL [HTTP/1.1]
        (method, url) = parse_request_line(trimmed);
        iter.next();
        break;
    }

    if url.is_empty() {
        return None;
    }

    let mut headers: Vec<(String, String)> = Vec::new();
    while let Some(&&line) = iter.peek() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            iter.next();
            break;
        }
        if trimmed.starts_with('>') || trimmed.starts_with("<>") {
            // Response handler / response reference right after the headers.
            break;
        }
        if trimmed.starts_with('#') || trimmed.starts_with("//") {
            iter.next();
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
        iter.next();
    }

    let rest: Vec<&str> = iter.copied().collect();
    let (body_lines, response_handler) = split_body_and_handler(&rest);
    let body_lines: Vec<String> = body_lines
        .into_iter()
        .filter(|l| {
            let t = l.trim();
            !t.starts_with("# @assert ")
                && !t.starts_with("// @assert ")
                && !t.starts_with("# @extract ")
                && !t.starts_with("// @extract ")
        })
        .collect();
    let body_str = body_lines.join("\n").trim().to_string();
    let body = if body_str.is_empty() {
        None
    } else {
        Some(body_str)
    };

    let is_ws = method == "WEBSOCKET" || url.starts_with("ws://") || url.starts_with("wss://");
    let is_grpc = method == "GRPC" || url.starts_with("grpc://") || url.starts_with("grpcs://");
    let is_mqtt = method == "MQTT" || url.starts_with("mqtt://") || url.starts_with("mqtts://");
    let is_gql = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("X-Request-Type") && v.eq_ignore_ascii_case("GraphQL")
    });
    let is_sse = method == "SSE"
        || headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("Accept") && v.to_lowercase().contains("text/event-stream")
        });

    let protocol = if is_ws {
        RequestProtocol::WebSocket
    } else if is_grpc {
        RequestProtocol::Grpc
    } else if is_mqtt {
        RequestProtocol::Mqtt
    } else if is_gql {
        RequestProtocol::GraphQL
    } else if is_sse {
        RequestProtocol::Sse
    } else {
        RequestProtocol::Http
    };

    let name = if title.is_empty() {
        format!("{method} {url}")
    } else {
        title
    };

    Some(ParsedRequest {
        index,
        name,
        method: if is_ws {
            "WEBSOCKET".into()
        } else if is_grpc {
            "GRPC".into()
        } else if is_mqtt {
            "MQTT".into()
        } else if is_sse && method == "SSE" {
            "SSE".into()
        } else {
            method
        },
        url,
        protocol,
        headers,
        body,
        start_line,
        asserts,
        extracts,
        inherit_auth,
        response_handler,
        comments: leading_comments(lines),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_load_settings_when_saving() {
        let src = "@baseUrl = http://localhost\n# @load users = 50\n# @load max-p95 = {{limit}}\n# @load ramp\n\n### A\nGET {{baseUrl}}/a\n";
        let parsed = parse_http_file(src);
        let expected = [("users", "50"), ("max-p95", "{{limit}}"), ("ramp", "")]
            .map(|(k, v)| (k.to_string(), v.to_string()));
        assert_eq!(parsed.load, expected);
        assert_eq!(parse_http_file(&serialize_http_file(&parsed)).load, expected);
        assert_eq!(parsed.requests.len(), 1);
    }

    #[test]
    fn parses_multiple_requests_and_protocols() {
        let src = r#"
@baseUrl = https://api.example.com

### Get Users
GET {{baseUrl}}/users
Authorization: Bearer abc

### GraphQL Query
POST {{baseUrl}}/graphql
X-Request-Type: GraphQL

query { users { id } }

### Live WS
WEBSOCKET wss://echo.websocket.events
{"hello":"world"}
"#;

        let parsed = parse_http_file(src);
        assert_eq!(parsed.file_vars.get("baseUrl").unwrap(), "https://api.example.com");
        assert_eq!(parsed.requests.len(), 3);
        assert_eq!(parsed.requests[0].protocol, RequestProtocol::Http);
        assert_eq!(parsed.requests[1].protocol, RequestProtocol::GraphQL);
        assert_eq!(parsed.requests[2].protocol, RequestProtocol::WebSocket);

        let serialized = serialize_http_file(&parsed);
        let reparsed = parse_http_file(&serialized);
        assert_eq!(reparsed.requests.len(), 3);
        assert_eq!(reparsed.requests[0].url, "{{baseUrl}}/users");
    }

    #[test]
    fn parses_and_applies_collection_auth_inheritance() {
        let src = r#"@baseUrl = https://api.example.com
# @collection-auth Authorization: Bearer {{token}}

### Inherited Request
GET {{baseUrl}}/me
Accept: application/json
# @auth inherit

### Custom Request
GET {{baseUrl}}/public
"#;

        let parsed = parse_http_file(src);
        assert_eq!(
            parsed.collection_auth,
            vec![("Authorization".to_string(), "Bearer {{token}}".to_string())]
        );
        assert!(parsed.requests[0].inherit_auth);
        assert!(!parsed.requests[1].inherit_auth);

        let effective_0 = crate::runner::resolve_effective_headers(&parsed.requests[0], &parsed.collection_auth);
        assert!(effective_0.iter().any(|(k, v)| k == "Authorization" && v == "Bearer {{token}}"));
        assert!(effective_0.iter().any(|(k, v)| k == "Accept" && v == "application/json"));

        let effective_1 = crate::runner::resolve_effective_headers(&parsed.requests[1], &parsed.collection_auth);
        assert!(!effective_1.iter().any(|(k, _)| k == "Authorization"));

        let serialized = serialize_http_file(&parsed);
        let reparsed = parse_http_file(&serialized);
        assert_eq!(reparsed.collection_auth, parsed.collection_auth);
        assert!(reparsed.requests[0].inherit_auth);
        assert!(!reparsed.requests[1].inherit_auth);
    }
}
