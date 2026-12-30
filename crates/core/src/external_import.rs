use crate::http_file::{serialize_http_file, ParsedHttpFile, ParsedRequest, RequestProtocol};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};

fn sanitize_filename(name: &str) -> String {
    let s: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() {
        "imported".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Parse a single JSON or YAML API file (Postman, Insomnia, OpenAPI, or generic requests)
/// directly into an in-memory `ParsedHttpFile` without converting to `.http` on disk.
pub fn parse_json_or_yaml_to_parsed_file(raw: &str) -> Result<ParsedHttpFile, String> {
    let doc: Value = serde_json::from_str(raw)
        .or_else(|_| serde_yaml::from_str(raw))
        .map_err(|e| format!("Invalid JSON/YAML: {e}"))?;

    if doc.get("paths").is_some() || doc.get("openapi").is_some() || doc.get("swagger").is_some() {
        let base_url = doc
            .get("servers")
            .and_then(|s| s.as_array())
            .and_then(|arr| arr.first())
            .and_then(|s| s.get("url"))
            .and_then(|u| u.as_str())
            .unwrap_or("https://api.example.com")
            .trim_end_matches('/')
            .to_string();
        let mut vars = HashMap::new();
        vars.insert("baseUrl".to_string(), base_url);
        let mut requests = Vec::new();
        if let Some(paths) = doc.get("paths").and_then(|p| p.as_object()) {
            let http_methods = ["get", "post", "put", "patch", "delete", "head", "options"];
            for (path_str, path_item) in paths {
                let Some(ops) = path_item.as_object() else { continue };
                for m in http_methods {
                    let Some(op) = ops.get(m).and_then(|v| v.as_object()) else { continue };
                    let summary = op
                        .get("summary")
                        .or_else(|| op.get("operationId"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("{} {}", m.to_uppercase(), path_str));
                    requests.push(ParsedRequest {
                        index: requests.len(),
                        name: summary,
                        method: m.to_uppercase(),
                        url: format!("{{{{baseUrl}}}}{path_str}"),
                        protocol: RequestProtocol::Http,
                        headers: vec![],
                        body: None,
                        start_line: 0,
                        asserts: vec![],
                        extracts: vec![],
                        inherit_auth: false,
                        response_handler: None,
                        comments: vec![],
                    });
                }
            }
        }
        return Ok(ParsedHttpFile {
            file_vars: vars,
            collection_auth: vec![],
            load: Vec::new(),
            requests,
        });
    }

    if doc.get("item").and_then(|v| v.as_array()).is_some() {
        let mut file_vars = HashMap::new();
        if let Some(vars) = doc.get("variable").and_then(|v| v.as_array()) {
            for v in vars {
                if v.get("disabled").and_then(|d| d.as_bool()) == Some(true) {
                    continue;
                }
                if let Some(k) = v.get("key").and_then(|x| x.as_str()) {
                    let val = v.get("value").and_then(|x| x.as_str()).unwrap_or_default().to_string();
                    file_vars.insert(k.to_string(), val);
                }
            }
        }
        let mut requests = Vec::new();
        collect_postman_items(&doc, &mut requests);
        return Ok(ParsedHttpFile {
            file_vars,
            collection_auth: vec![],
            load: Vec::new(),
            requests,
        });
    }

    if doc.get("_type").and_then(|v| v.as_str()) == Some("export")
        && doc.get("resources").and_then(|v| v.as_array()).is_some()
    {
        let mut requests = Vec::new();
        if let Some(resources) = doc.get("resources").and_then(|v| v.as_array()) {
            for res in resources {
                if res.get("_type").and_then(|v| v.as_str()) == Some("request") {
                    let mut headers = Vec::new();
                    if let Some(hdrs) = res.get("headers").and_then(|v| v.as_array()) {
                        for h in hdrs {
                            if h.get("disabled").and_then(|d| d.as_bool()) == Some(true) { continue; }
                            if let (Some(k), Some(v)) = (h.get("name").and_then(|x| x.as_str()), h.get("value").and_then(|x| x.as_str())) {
                                headers.push((k.to_string(), v.to_string()));
                            }
                        }
                    }
                    requests.push(ParsedRequest {
                        index: requests.len(),
                        name: res.get("name").and_then(|v| v.as_str()).unwrap_or("Request").to_string(),
                        method: res.get("method").and_then(|v| v.as_str()).unwrap_or("GET").to_uppercase(),
                        url: res.get("url").and_then(|v| v.as_str()).unwrap_or("https://example.com").to_string(),
                        protocol: RequestProtocol::Http,
                        headers,
                        body: res.pointer("/body/text").and_then(|t| t.as_str()).map(|s| s.to_string()),
                        start_line: 0,
                        asserts: vec![],
                        extracts: vec![],
                        inherit_auth: false,
                        response_handler: None,
                        comments: vec![],
                    });
                }
            }
        }
        return Ok(ParsedHttpFile {
            file_vars: HashMap::new(),
            collection_auth: vec![],
            load: Vec::new(),
            requests,
        });
    }

    // Generic JSON/YAML (including BidHero's own JSON/YAML round-trip format)
    if let Ok(direct) = serde_json::from_value::<ParsedHttpFile>(doc.clone()) {
        if !direct.requests.is_empty() || doc.get("requests").is_some() {
            return Ok(direct);
        }
    }

    let items: Vec<&Value> = if let Some(arr) = doc.as_array() {
        arr.iter().collect()
    } else if let Some(arr) = doc.get("requests").and_then(|v| v.as_array()) {
        arr.iter().collect()
    } else if doc.get("url").is_some() {
        vec![&doc]
    } else {
        return Err("Unsupported JSON/YAML collection format".to_string());
    };

    let mut requests = Vec::new();
    for (idx, item) in items.into_iter().enumerate() {
        let Some(url) = item.get("url").and_then(|v| v.as_str()) else { continue };
        let method = item.get("method").and_then(|v| v.as_str()).unwrap_or("GET").to_uppercase();
        let name = item.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()).unwrap_or_else(|| format!("{method} {url}"));
        let mut headers = Vec::new();
        if let Some(obj) = item.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in obj {
                if let Some(vs) = v.as_str() { headers.push((k.clone(), vs.to_string())); }
            }
        }
        let body = item.get("body").and_then(|b| match b {
            Value::String(s) => Some(s.clone()),
            other if !other.is_null() => serde_json::to_string_pretty(other).ok(),
            _ => None,
        });
        requests.push(ParsedRequest {
            index: idx,
            name,
            method,
            url: url.to_string(),
            protocol: RequestProtocol::Http,
            headers,
            body,
            start_line: 0,
            asserts: vec![],
            extracts: vec![],
            inherit_auth: false,
                        response_handler: None,
                        comments: vec![],
        });
    }

    Ok(ParsedHttpFile {
        file_vars: HashMap::new(),
        collection_auth: vec![],
        load: Vec::new(),
        requests,
    })
}

/// Parse collection content based on file extension (`.http`/`.http.tmp`, `.bru`, `.json`, `.yaml`/`.yml`).
pub fn parse_collection_for_path(file_path: Option<&str>, content: &str) -> ParsedHttpFile {
    let lower = file_path.unwrap_or("").to_lowercase();
    if lower.ends_with(".bru") {
        parse_bru_to_parsed_file(content)
    } else if lower.ends_with(".json") || lower.ends_with(".yaml") || lower.ends_with(".yml") {
        parse_json_or_yaml_to_parsed_file(content).unwrap_or_else(|_| ParsedHttpFile {
            file_vars: HashMap::new(),
            collection_auth: vec![],
            load: Vec::new(),
            requests: vec![],
        })
    } else {
        crate::http_file::parse_http_file(content)
    }
}

/// Serialize a `ParsedHttpFile` into `.http`, `.bru`, `.json`, or `.yaml`/`.yml` depending on `file_path`.
pub fn serialize_collection_for_path(file_path: Option<&str>, parsed: &ParsedHttpFile) -> String {
    let lower = file_path.unwrap_or("").to_lowercase();
    if lower.ends_with(".bru") {
        serialize_parsed_to_bru(parsed)
    } else if lower.ends_with(".json") {
        serde_json::to_string_pretty(parsed).unwrap_or_else(|_| serialize_http_file(parsed))
    } else if lower.ends_with(".yaml") || lower.ends_with(".yml") {
        serde_yaml::to_string(parsed).unwrap_or_else(|_| serialize_http_file(parsed))
    } else {
        serialize_http_file(parsed)
    }
}

/// Parse a Bruno `.bru` request file into `ParsedHttpFile`.
pub fn parse_bru_to_parsed_file(raw: &str) -> ParsedHttpFile {
    let mut blocks: Vec<(String, Vec<String>)> = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();
    let mut depth: i32 = 0;

    for line in raw.lines() {
        let trimmed = line.trim();
        if current_name.is_none() {
            if let Some(head) = trimmed.strip_suffix('{') {
                current_name = Some(head.trim().to_lowercase());
                current_lines.clear();
                depth = 1;
            }
            continue;
        }
        let opens = line.chars().filter(|&c| c == '{').count() as i32;
        let closes = line.chars().filter(|&c| c == '}').count() as i32;
        depth += opens - closes;
        if depth <= 0 {
            if let Some(bname) = current_name.take() {
                blocks.push((bname, std::mem::take(&mut current_lines)));
            }
            depth = 0;
        } else {
            current_lines.push(line.to_string());
        }
    }

    let kv_pairs = |lines: &[String]| -> Vec<(String, String)> {
        lines
            .iter()
            .filter_map(|l| {
                let t = l.trim();
                if t.is_empty() || t.starts_with('#') {
                    return None;
                }
                let (k, v) = t.split_once(':')?;
                Some((k.trim().to_string(), v.trim().to_string()))
            })
            .collect()
    };

    let mut req_name = String::new();
    let mut method = "GET".to_string();
    let mut url = "https://example.com".to_string();
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut body: Option<String> = None;
    let mut file_vars: HashMap<String, String> = HashMap::new();

    for (bname, blines) in blocks {
        if bname == "meta" {
            for (k, v) in kv_pairs(&blines) {
                if k == "name" {
                    req_name = v;
                }
            }
        } else if matches!(
            bname.as_str(),
            "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "ws" | "grpc"
        ) {
            method = if bname == "ws" {
                "WEBSOCKET".to_string()
            } else {
                bname.to_uppercase()
            };
            for (k, v) in kv_pairs(&blines) {
                if k == "url" {
                    url = v;
                }
            }
        } else if bname == "headers" {
            for (k, v) in kv_pairs(&blines) {
                let key = k.strip_prefix('~').unwrap_or(&k).trim().to_string();
                if !k.starts_with('~') {
                    headers.push((key, v));
                }
            }
        } else if bname == "auth:bearer" {
            for (k, v) in kv_pairs(&blines) {
                if k == "token" {
                    headers.push(("Authorization".to_string(), format!("Bearer {v}")));
                }
            }
        } else if bname == "auth:apikey" {
            let mut key = String::from("X-API-Key");
            let mut val = String::new();
            for (k, v) in kv_pairs(&blines) {
                if k == "key" {
                    key = v;
                } else if k == "value" {
                    val = v;
                }
            }
            headers.push((key, val));
        } else if bname == "body:json" || bname == "body:text" || bname == "body:graphql" {
            let text = blines
                .iter()
                .map(|l| l.strip_prefix("  ").unwrap_or(l))
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string();
            if !text.is_empty() {
                body = Some(text);
                if bname == "body:json"
                    && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Type"))
                {
                    headers.push(("Content-Type".to_string(), "application/json".to_string()));
                }
            }
        } else if bname == "vars" || bname == "vars:pre-request" {
            for (k, v) in kv_pairs(&blines) {
                file_vars.insert(k, v);
            }
        }
    }

    if req_name.is_empty() {
        req_name = format!("{method} {url}");
    }

    ParsedHttpFile {
        file_vars,
        collection_auth: vec![],
        load: Vec::new(),
        requests: vec![ParsedRequest {
            index: 0,
            name: req_name,
            protocol: if method == "WEBSOCKET" {
                RequestProtocol::WebSocket
            } else if method == "GRPC" {
                RequestProtocol::Grpc
            } else {
                RequestProtocol::Http
            },
            method,
            url,
            headers,
            body,
            start_line: 0,
            asserts: vec![],
            extracts: vec![],
            inherit_auth: false,
                        response_handler: None,
                        comments: vec![],
        }],
    }
}

/// Serialize the first request in `ParsedHttpFile` into Bruno `.bru` syntax.
pub fn serialize_parsed_to_bru(parsed: &ParsedHttpFile) -> String {
    let Some(req) = parsed.requests.first() else {
        return String::new();
    };
    let mut out = String::new();
    out.push_str(&format!(
        "meta {{\n  name: {}\n  type: http\n  seq: 1\n}}\n\n",
        req.name
    ));
    let m_lower = if req.method == "WEBSOCKET" {
        "ws".to_string()
    } else {
        req.method.to_lowercase()
    };
    let body_mode = if req.body.as_ref().is_some_and(|b| !b.trim().is_empty()) {
        "json"
    } else {
        "none"
    };
    out.push_str(&format!(
        "{m_lower} {{\n  url: {}\n  body: {body_mode}\n  auth: none\n}}\n",
        req.url
    ));
    if !req.headers.is_empty() {
        out.push_str("\nheaders {\n");
        for (k, v) in &req.headers {
            out.push_str(&format!("  {k}: {v}\n"));
        }
        out.push_str("}\n");
    }
    if let Some(b) = &req.body {
        let trimmed = b.trim();
        if !trimmed.is_empty() {
            out.push_str("\nbody:json {\n");
            for line in trimmed.lines() {
                out.push_str(&format!("  {line}\n"));
            }
            out.push_str("}\n");
        }
    }
    out
}

/// Import an external API file (JSON or YAML):
/// auto-detects OpenAPI/Swagger, Postman Collection v2.x, Postman Environment,
/// Insomnia Export (JSON/YAML), or a generic request object/array.
pub fn import_external_json_or_yaml(
    workspace_root: &Path,
    raw: &str,
) -> Result<Vec<String>, String> {
    let doc: Value = serde_json::from_str(raw)
        .or_else(|_| serde_yaml::from_str(raw))
        .map_err(|e| format!("Invalid JSON/YAML: {e}"))?;

    if doc.get("paths").is_some() || doc.get("openapi").is_some() || doc.get("swagger").is_some() {
        return crate::openapi::import_openapi_spec(workspace_root, raw);
    }

    if doc.get("item").and_then(|v| v.as_array()).is_some() {
        return import_postman_collection(workspace_root, &doc);
    }

    if doc.get("values").and_then(|v| v.as_array()).is_some() {
        return import_postman_environment(workspace_root, &doc);
    }

    if doc.get("_type").and_then(|v| v.as_str()) == Some("export")
        && doc.get("resources").and_then(|v| v.as_array()).is_some()
    {
        return import_insomnia_export(workspace_root, &doc);
    }

    import_generic_requests(workspace_root, &doc)
}

fn import_postman_collection(workspace_root: &Path, doc: &Value) -> Result<Vec<String>, String> {
    let col_name = doc
        .pointer("/info/name")
        .and_then(|v| v.as_str())
        .unwrap_or("postman-collection");

    let mut file_vars = HashMap::new();
    if let Some(vars) = doc.get("variable").and_then(|v| v.as_array()) {
        for v in vars {
            if v.get("disabled").and_then(|d| d.as_bool()) == Some(true) {
                continue;
            }
            if let Some(k) = v.get("key").and_then(|x| x.as_str()) {
                let val = v
                    .get("value")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                file_vars.insert(k.to_string(), val);
            }
        }
    }

    let mut grouped: BTreeMap<String, Vec<ParsedRequest>> = BTreeMap::new();
    let root_items = doc
        .get("item")
        .and_then(|v| v.as_array())
        .ok_or("Postman collection missing `item` array")?;

    for item in root_items {
        if item.get("item").and_then(|v| v.as_array()).is_some() {
            let folder_name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(col_name);
            let group_key = sanitize_filename(folder_name);
            collect_postman_items(item, &mut grouped.entry(group_key).or_default());
        } else if let Some(req) = parse_postman_request(item, 0) {
            grouped
                .entry(sanitize_filename(col_name))
                .or_default()
                .push(req);
        }
    }

    write_grouped_collections(workspace_root, grouped, &file_vars)
}

fn collect_postman_items(folder: &Value, out: &mut Vec<ParsedRequest>) {
    if let Some(items) = folder.get("item").and_then(|v| v.as_array()) {
        for child in items {
            if child.get("item").and_then(|v| v.as_array()).is_some() {
                collect_postman_items(child, out);
            } else if let Some(req) = parse_postman_request(child, out.len()) {
                out.push(req);
            }
        }
    }
}

fn parse_postman_request(item: &Value, idx: usize) -> Option<ParsedRequest> {
    let req_obj = item.get("request")?;
    let name = item
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Request")
        .to_string();
    let method = req_obj
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("GET")
        .to_uppercase();

    let url = match req_obj.get("url") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(map)) => map
            .get("raw")
            .and_then(|v| v.as_str())
            .unwrap_or("https://example.com")
            .to_string(),
        _ => "https://example.com".to_string(),
    };

    let mut headers: Vec<(String, String)> = Vec::new();
    if let Some(hdrs) = req_obj.get("header").and_then(|v| v.as_array()) {
        for h in hdrs {
            if h.get("disabled").and_then(|d| d.as_bool()) == Some(true) {
                continue;
            }
            if let (Some(k), Some(v)) = (
                h.get("key").and_then(|x| x.as_str()),
                h.get("value").and_then(|x| x.as_str()),
            ) {
                headers.push((k.to_string(), v.to_string()));
            }
        }
    }

    if let Some(auth) = req_obj.get("auth") {
        match auth.get("type").and_then(|v| v.as_str()) {
            Some("bearer") => {
                if let Some(tok) = find_kv_attr(auth.get("bearer"), "token") {
                    headers.push(("Authorization".to_string(), format!("Bearer {tok}")));
                }
            }
            Some("apikey") => {
                if let (Some(k), Some(v)) = (
                    find_kv_attr(auth.get("apikey"), "key"),
                    find_kv_attr(auth.get("apikey"), "value"),
                ) {
                    headers.push((k, v));
                }
            }
            _ => {}
        }
    }

    let body = req_obj.get("body").and_then(|b| {
        match b.get("mode").and_then(|m| m.as_str()) {
            Some("raw") => b.get("raw").and_then(|r| r.as_str()).map(|s| s.to_string()),
            Some("urlencoded") => b.get("urlencoded").and_then(|arr| arr.as_array()).map(|rows| {
                rows.iter()
                    .filter_map(|r| {
                        let k = r.get("key")?.as_str()?;
                        let v = r.get("value").and_then(|x| x.as_str()).unwrap_or("");
                        Some(format!("{k}={v}"))
                    })
                    .collect::<Vec<_>>()
                    .join("&")
            }),
            Some("graphql") => b.pointer("/graphql/query").and_then(|q| q.as_str()).map(|s| s.to_string()),
            _ => None,
        }
    });

    if body.is_some()
        && !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("Content-Type"))
    {
        if req_obj
            .pointer("/body/mode")
            .and_then(|m| m.as_str())
            == Some("urlencoded")
        {
            headers.push((
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            ));
        } else {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
    }

    Some(ParsedRequest {
        index: idx,
        name,
        method,
        url,
        protocol: RequestProtocol::Http,
        headers,
        body,
        start_line: 0,
        asserts: vec![],
        extracts: vec![],
        inherit_auth: false,
                        response_handler: None,
                        comments: vec![],
    })
}

fn find_kv_attr(arr_opt: Option<&Value>, key_name: &str) -> Option<String> {
    let arr = arr_opt?.as_array()?;
    for item in arr {
        if item.get("key").and_then(|k| k.as_str()) == Some(key_name) {
            return item
                .get("value")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }
    }
    None
}

fn import_postman_environment(workspace_root: &Path, doc: &Value) -> Result<Vec<String>, String> {
    let env_name = doc
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("imported");
    let mut env_vars = Map::new();

    if let Some(values) = doc.get("values").and_then(|v| v.as_array()) {
        for item in values {
            if item.get("enabled").and_then(|e| e.as_bool()) == Some(false) {
                continue;
            }
            if let Some(k) = item.get("key").and_then(|x| x.as_str()) {
                let v = item
                    .get("value")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                env_vars.insert(k.to_string(), Value::String(v));
            }
        }
    }

    merge_into_env_file(workspace_root, env_name, Value::Object(env_vars))?;
    Ok(vec!["http-client.env.json".to_string()])
}

fn import_insomnia_export(workspace_root: &Path, doc: &Value) -> Result<Vec<String>, String> {
    let resources = doc
        .get("resources")
        .and_then(|v| v.as_array())
        .ok_or("Insomnia export missing `resources`")?;

    let mut group_names: HashMap<String, String> = HashMap::new();
    for res in resources {
        if res.get("_type").and_then(|v| v.as_str()) == Some("request_group") {
            if let (Some(id), Some(name)) = (
                res.get("_id").and_then(|v| v.as_str()),
                res.get("name").and_then(|v| v.as_str()),
            ) {
                group_names.insert(id.to_string(), sanitize_filename(name));
            }
        }
    }

    let mut grouped: BTreeMap<String, Vec<ParsedRequest>> = BTreeMap::new();
    let mut created_files = Vec::new();

    for res in resources {
        match res.get("_type").and_then(|v| v.as_str()) {
            Some("environment") => {
                if let Some(data) = res.get("data").and_then(|v| v.as_object()) {
                    let name = res
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("insomnia");
                    merge_into_env_file(workspace_root, name, Value::Object(data.clone()))?;
                    if !created_files.contains(&"http-client.env.json".to_string()) {
                        created_files.push("http-client.env.json".to_string());
                    }
                }
            }
            Some("request") => {
                let parent_id = res
                    .get("parentId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let group = group_names
                    .get(parent_id)
                    .cloned()
                    .unwrap_or_else(|| "insomnia".to_string());
                let list = grouped.entry(group).or_default();
                let mut headers = Vec::new();
                if let Some(hdrs) = res.get("headers").and_then(|v| v.as_array()) {
                    for h in hdrs {
                        if h.get("disabled").and_then(|d| d.as_bool()) == Some(true) {
                            continue;
                        }
                        if let (Some(k), Some(v)) = (
                            h.get("name").and_then(|x| x.as_str()),
                            h.get("value").and_then(|x| x.as_str()),
                        ) {
                            headers.push((k.to_string(), v.to_string()));
                        }
                    }
                }
                let body = res
                    .pointer("/body/text")
                    .and_then(|t| t.as_str())
                    .map(|s| s.to_string());
                list.push(ParsedRequest {
                    index: list.len(),
                    name: res
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Request")
                        .to_string(),
                    method: res
                        .get("method")
                        .and_then(|v| v.as_str())
                        .unwrap_or("GET")
                        .to_uppercase(),
                    url: res
                        .get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("https://example.com")
                        .to_string(),
                    protocol: RequestProtocol::Http,
                    headers,
                    body,
                    start_line: 0,
                    asserts: vec![],
                    extracts: vec![],
                    inherit_auth: false,
                        response_handler: None,
                        comments: vec![],
                });
            }
            _ => {}
        }
    }

    let mut written = write_grouped_collections(workspace_root, grouped, &HashMap::new())?;
    created_files.append(&mut written);
    Ok(created_files)
}

fn import_generic_requests(workspace_root: &Path, doc: &Value) -> Result<Vec<String>, String> {
    let items: Vec<&Value> = if let Some(arr) = doc.as_array() {
        arr.iter().collect()
    } else if let Some(arr) = doc.get("requests").and_then(|v| v.as_array()) {
        arr.iter().collect()
    } else if doc.get("url").is_some() {
        vec![doc]
    } else {
        return Err(
            "Unsupported JSON/YAML format. Expected OpenAPI, Postman, Insomnia, or request list."
                .to_string(),
        );
    };

    let mut requests = Vec::new();
    for (idx, item) in items.into_iter().enumerate() {
        let Some(url) = item.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let method = item
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("GET")
            .to_uppercase();
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{method} {url}"));
        let mut headers = Vec::new();
        if let Some(obj) = item.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in obj {
                if let Some(vs) = v.as_str() {
                    headers.push((k.clone(), vs.to_string()));
                }
            }
        }
        let body = item.get("body").and_then(|b| match b {
            Value::String(s) => Some(s.clone()),
            other if !other.is_null() => serde_json::to_string_pretty(other).ok(),
            _ => None,
        });
        requests.push(ParsedRequest {
            index: idx,
            name,
            method,
            url: url.to_string(),
            protocol: RequestProtocol::Http,
            headers,
            body,
            start_line: 0,
            asserts: vec![],
            extracts: vec![],
            inherit_auth: false,
                        response_handler: None,
                        comments: vec![],
        });
    }

    if requests.is_empty() {
        return Err("No requests found in JSON/YAML file".to_string());
    }

    let mut grouped = BTreeMap::new();
    grouped.insert("imported".to_string(), requests);
    write_grouped_collections(workspace_root, grouped, &HashMap::new())
}

fn write_grouped_collections(
    workspace_root: &Path,
    grouped: BTreeMap<String, Vec<ParsedRequest>>,
    file_vars: &HashMap<String, String>,
) -> Result<Vec<String>, String> {
    let mut created = Vec::new();
    for (group, requests) in grouped {
        if requests.is_empty() {
            continue;
        }
        let file_name = format!("{group}.http");
        let parsed = ParsedHttpFile {
            file_vars: file_vars.clone(),
            collection_auth: vec![],
            load: Vec::new(),
            requests,
        };
        let content = serialize_http_file(&parsed);
        fs::write(workspace_root.join(&file_name), content).map_err(|e| e.to_string())?;
        created.push(file_name);
    }
    Ok(created)
}

fn merge_into_env_file(
    workspace_root: &Path,
    env_name: &str,
    vars_obj: Value,
) -> Result<(), String> {
    let env_path = workspace_root.join("http-client.env.json");
    let mut root_map = if let Ok(raw) = fs::read_to_string(&env_path) {
        serde_json::from_str::<Map<String, Value>>(&raw).unwrap_or_default()
    } else {
        Map::new()
    };
    root_map.insert(env_name.to_string(), vars_obj);
    let formatted = serde_json::to_string_pretty(&Value::Object(root_map))
        .map_err(|e| e.to_string())?;
    fs::write(env_path, format!("{formatted}\n")).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_postman_collection_and_env_json() {
        let dir = std::env::temp_dir().join("bid_hero_ext_postman_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let col_json = r#"{
          "info": { "name": "Demo API" },
          "variable": [{ "key": "baseUrl", "value": "https://api.demo.dev" }],
          "item": [
            {
              "name": "Users",
              "item": [
                {
                  "name": "Create User",
                  "request": {
                    "method": "POST",
                    "header": [{ "key": "X-App", "value": "bid" }],
                    "url": { "raw": "{{baseUrl}}/users" },
                    "body": { "mode": "raw", "raw": "{\"name\":\"Tony\"}" }
                  }
                }
              ]
            }
          ]
        }"#;

        let files = import_external_json_or_yaml(&dir, col_json).unwrap();
        assert_eq!(files, vec!["users.http".to_string()]);
        let saved = fs::read_to_string(dir.join("users.http")).unwrap();
        assert!(saved.contains("@baseUrl = https://api.demo.dev"));
        assert!(saved.contains("POST {{baseUrl}}/users"));

        let env_json = r#"{
          "name": "staging",
          "values": [{ "key": "baseUrl", "value": "https://stg.demo.dev", "enabled": true }]
        }"#;
        let env_files = import_external_json_or_yaml(&dir, env_json).unwrap();
        assert_eq!(env_files, vec!["http-client.env.json".to_string()]);
        let env_saved = fs::read_to_string(dir.join("http-client.env.json")).unwrap();
        assert!(env_saved.contains("https://stg.demo.dev"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_insomnia_yaml_export() {
        let dir = std::env::temp_dir().join("bid_hero_ext_insomnia_yaml_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let insomnia_yaml = r#"
_type: export
__export_format: 4
resources:
  - _id: fld_auth
    _type: request_group
    name: Auth
  - _id: req_1
    parentId: fld_auth
    _type: request
    name: Login
    method: POST
    url: https://example.com/login
    body:
      text: '{"email":"a@b.com"}'
"#;

        let files = import_external_json_or_yaml(&dir, insomnia_yaml).unwrap();
        assert_eq!(files, vec!["auth.http".to_string()]);
        let saved = fs::read_to_string(dir.join("auth.http")).unwrap();
        assert!(saved.contains("### Login"));
        assert!(saved.contains("POST https://example.com/login"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_and_serializes_bruno_bru_file() {
        let bru = r#"meta {
  name: Create Order
  type: http
  seq: 1
}

post {
  url: {{baseUrl}}/orders
  body: json
  auth: bearer
}

headers {
  X-Client: bidhero
}

auth:bearer {
  token: {{jwt}}
}

body:json {
  {
    "item": "camera"
  }
}
"#;
        let parsed = parse_collection_for_path(Some("orders/create.bru"), bru);
        assert_eq!(parsed.requests.len(), 1);
        assert_eq!(parsed.requests[0].name, "Create Order");
        assert_eq!(parsed.requests[0].method, "POST");
        assert_eq!(parsed.requests[0].url, "{{baseUrl}}/orders");
        assert!(parsed.requests[0].headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer {{jwt}}"));

        let out = serialize_collection_for_path(Some("orders/create.bru"), &parsed);
        assert!(out.contains("post {"));
        assert!(out.contains("url: {{baseUrl}}/orders"));
    }
}
