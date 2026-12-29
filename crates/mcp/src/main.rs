use http_client_core::{
    collection_runner, curl, env, http_file, openapi, recording, runner, workspace,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

mod record_cli;
mod ui_cli;

#[derive(Debug, Clone, Default)]
pub struct ServerConfig {
    pub default_workspace: Option<PathBuf>,
    pub read_only: bool,
}

impl ServerConfig {
    pub fn from_args_and_env() -> Self {
        let mut cfg = Self {
            default_workspace: std::env::var("BIDHERO_WORKSPACE")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from),
            read_only: matches!(
                std::env::var("BIDHERO_READ_ONLY").as_deref(),
                Ok("1" | "true" | "TRUE")
            ),
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--workspace" => {
                    if let Some(p) = args.next() {
                        cfg.default_workspace = Some(PathBuf::from(p));
                    }
                }
                "--read-only" => cfg.read_only = true,
                _ => {}
            }
        }
        cfg
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "record") {
        std::process::exit(record_cli::run(&args[1..]).await);
    }
    if args.first().is_some_and(|a| a == "ui" || a == "snapshot") {
        std::process::exit(ui_cli::run(&args).await);
    }
    let cfg = ServerConfig::from_args_and_env();
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_jsonrpc_line(trimmed, &cfg).await {
            let mut out = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string());
            out.push('\n');
            if stdout.write_all(out.as_bytes()).await.is_err() {
                break;
            }
            let _ = stdout.flush().await;
        }
    }
}

pub async fn handle_jsonrpc_line(line: &str, cfg: &ServerConfig) -> Option<Value> {
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") }
            }));
        }
    };

    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // JSON-RPC notifications have no `id` and expect no response.
    if id.is_none() || method == "notifications/initialized" {
        return None;
    }
    let id = id.unwrap();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "bid-hero-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": all_tools() }
        })),
        "tools/call" => {
            let tool_name = params
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = match ui_cli::call_tool(tool_name, &args, cfg.read_only).await {
                Some(result) => result,
                None => dispatch_tool(tool_name, &args, cfg)
                    .await
                    .map(|text| vec![json!({ "type": "text", "text": text })]),
            };
            let res = match result {
                Ok(content) => json!({
                    "content": content,
                    "isError": false
                }),
                Err(err) => json!({
                    "content": [{ "type": "text", "text": err }],
                    "isError": true
                }),
            };
            Some(json!({ "jsonrpc": "2.0", "id": id, "result": res }))
        }
        other => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {other}") }
        })),
    }
}

fn all_tools() -> Vec<Value> {
    let mut tools = tool_definitions().as_array().cloned().unwrap_or_default();
    tools.extend(ui_cli::tool_definitions());
    tools
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_workspaces",
            "description": "List saved BidHero workspaces on this machine.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_collections",
            "description": "List all .http collections and *.http.tmp drafts in a workspace.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "workspace_path": { "type": "string", "description": "Path to workspace folder (optional if configured via --workspace)." }
                }
            }
        },
        {
            "name": "read_collection",
            "description": "Parse a .http or .http.tmp file into structured requests, file variables, and collection auth metadata.",
            "inputSchema": {
                "type": "object",
                "required": ["rel_file"],
                "properties": {
                    "workspace_path": { "type": "string" },
                    "rel_file": { "type": "string", "description": "Relative path to .http or .http.tmp file." }
                }
            }
        },
        {
            "name": "list_environments",
            "description": "List available environment names (e.g. dev, staging, prod) without exposing private secret values.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "workspace_path": { "type": "string" }
                }
            }
        },
        {
            "name": "run_request",
            "description": "Execute a request from a .http file (by rel_file + request_index) or from raw http_content using active_env.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "workspace_path": { "type": "string" },
                    "rel_file": { "type": "string", "description": "Relative path to .http file." },
                    "request_index": { "type": "integer", "description": "Zero-based request index inside rel_file (default 0)." },
                    "http_content": { "type": "string", "description": "Optional inline .http content to run instead of reading rel_file." },
                    "active_env": { "type": "string", "description": "Optional environment name (e.g. dev)." }
                }
            }
        },
        {
            "name": "run_collection",
            "description": "Run all requests in a .http collection sequentially with variable extraction chaining and assertions.",
            "inputSchema": {
                "type": "object",
                "required": ["rel_file"],
                "properties": {
                    "workspace_path": { "type": "string" },
                    "rel_file": { "type": "string" },
                    "active_env": { "type": "string" }
                }
            }
        },
        {
            "name": "create_draft",
            "description": "Save a local scratchpad *.http.tmp draft in the workspace (automatically gitignored).",
            "inputSchema": {
                "type": "object",
                "required": ["name", "content"],
                "properties": {
                    "workspace_path": { "type": "string" },
                    "name": { "type": "string", "description": "Draft name (without .http.tmp)." },
                    "content": { "type": "string", "description": "Standard .http request content." }
                }
            }
        },
        {
            "name": "import_curl",
            "description": "Convert a curl command to .http format, optionally saving it as a draft or appending to a collection.",
            "inputSchema": {
                "type": "object",
                "required": ["curl_cmd"],
                "properties": {
                    "workspace_path": { "type": "string" },
                    "curl_cmd": { "type": "string" },
                    "save_as_draft": { "type": "string", "description": "Optional draft name to save." },
                    "target_collection": { "type": "string", "description": "Optional relative .http collection path to append to." }
                }
            }
        },
        {
            "name": "import_openapi",
            "description": "Import an OpenAPI 3.x JSON or YAML specification into .http collection files in the workspace.",
            "inputSchema": {
                "type": "object",
                "required": ["spec"],
                "properties": {
                    "workspace_path": { "type": "string" },
                    "spec": { "type": "string", "description": "OpenAPI 3.x JSON or YAML text." }
                }
            }
        },
        {
            "name": "record_app",
            "description": "Record the running BidHero window as an animated WebP while it plays a script. Requests go to a local mock server, except to hosts listed in live_hosts. Needs the macOS app open with Settings > Allow recording turned on. Records the workspace that is open in the app, for at most 60 seconds.",
            "inputSchema": {
                "type": "object",
                "required": ["steps"],
                "properties": {
                    "steps": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": recording::MAX_STEPS,
                        "description": "Actions to play in order. Fields per action: open_request {file, index}; set_url {url}; set_body {body}; select_tab {tab}; send {}; run_collection {file}; set_theme {theme}; click {code}; menu {code}; type {code, text}; wait {ms}. Codes come from ui_snapshot. Edits are not saved.",
                        "items": {
                            "type": "object",
                            "required": ["action"],
                            "properties": {
                                "action": { "type": "string", "enum": ["open_request", "set_url", "set_body", "select_tab", "send", "run_collection", "set_theme", "click", "menu", "type", "wait"] },
                                "file": { "type": "string", "description": "Collection path relative to the workspace, as in list_collections." },
                                "index": { "type": "integer", "description": "Zero-based request index (default 0)." },
                                "url": { "type": "string" },
                                "body": { "type": "string" },
                                "tab": { "type": "string", "enum": recording::TABS },
                                "theme": { "type": "string", "enum": recording::THEMES },
                                "code": { "type": "string", "description": "Control code from ui_snapshot, such as env.menu." },
                                "text": { "type": "string" },
                                "ms": { "type": "integer" }
                            }
                        }
                    },
                    "live_hosts": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Hosts whose requests are really sent, e.g. [\"api.example.com\"]; all others are mocked. Exact host names only: no scheme, port, path or wildcard. Needs Settings > Allow live requests while recording. Real requests can change real data, so ask the user first."
                    },
                    "output_path": { "type": "string", "description": "Absolute path of a new .webp file (default: a timestamped file in Downloads)." },
                    "fps": { "type": "integer", "minimum": 1, "maximum": recording::MAX_FPS, "description": "Frames per second (default 8)." }
                }
            }
        }
    ])
}

fn resolve_workspace(args: &Value, cfg: &ServerConfig) -> Result<PathBuf, String> {
    if let Some(p) = args
        .get("workspace_path")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        return Ok(PathBuf::from(p));
    }
    if let Some(p) = &cfg.default_workspace {
        return Ok(p.clone());
    }
    let saved = workspace::load_saved_workspaces();
    if let Some(first) = saved.first() {
        return Ok(PathBuf::from(&first.path));
    }
    Err("workspace_path is required (or pass --workspace <dir> / BIDHERO_WORKSPACE)".to_string())
}

fn resolve_rel_path(ws: &Path, rel: &str) -> PathBuf {
    let p = PathBuf::from(rel);
    if p.is_absolute() {
        p
    } else {
        ws.join(p)
    }
}

fn require_writable(cfg: &ServerConfig, tool: &str) -> Result<(), String> {
    if cfg.read_only {
        Err(format!("Tool '{tool}' is disabled in --read-only mode"))
    } else {
        Ok(())
    }
}

async fn dispatch_tool(name: &str, args: &Value, cfg: &ServerConfig) -> Result<String, String> {
    match name {
        "list_workspaces" => {
            let list = workspace::load_saved_workspaces();
            serde_json::to_string_pretty(&list).map_err(|e| e.to_string())
        }
        "list_collections" => {
            let ws = resolve_workspace(args, cfg)?;
            let settings = workspace::load_app_settings();
            let drafts_dir = settings.drafts_dir.map(PathBuf::from);
            let tree = workspace::get_workspace_tree(&ws, drafts_dir.as_deref())
                .map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&tree).map_err(|e| e.to_string())
        }
        "read_collection" => {
            let ws = resolve_workspace(args, cfg)?;
            let rel = args
                .get("rel_file")
                .and_then(|v| v.as_str())
                .ok_or("Missing required argument: rel_file")?;
            let content =
                fs::read_to_string(resolve_rel_path(&ws, rel)).map_err(|e| e.to_string())?;
            let parsed = http_file::parse_http_file(&content);
            serde_json::to_string_pretty(&parsed).map_err(|e| e.to_string())
        }
        "list_environments" => {
            let ws = resolve_workspace(args, cfg)?;
            let envs = env::load_environments(&ws);
            // Return only environment names (never leak private secrets).
            serde_json::to_string_pretty(&json!({ "names": envs.names }))
                .map_err(|e| e.to_string())
        }
        "run_request" => {
            let ws = resolve_workspace(args, cfg).ok();
            let active_env = args.get("active_env").and_then(|v| v.as_str());
            let mut file_path = None;
            let content = if let Some(inline) = args.get("http_content").and_then(|v| v.as_str()) {
                inline.to_string()
            } else {
                let ws_path = ws
                    .as_ref()
                    .ok_or("workspace_path is required when running rel_file")?;
                let rel = args
                    .get("rel_file")
                    .and_then(|v| v.as_str())
                    .ok_or("Provide either rel_file or http_content")?;
                let full = resolve_rel_path(ws_path, rel);
                let raw = fs::read_to_string(&full).map_err(|e| e.to_string())?;
                file_path = Some(full);
                raw
            };
            let parsed = http_file::parse_http_file(&content);
            let idx = args
                .get("request_index")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let req = parsed
                .requests
                .get(idx)
                .ok_or_else(|| format!("Request index {idx} not found"))?;
            let globals = std::collections::HashMap::new();
            let ctx = runner::RequestContext {
                workspace_root: ws.as_deref(),
                file_path: file_path.as_deref(),
                active_env,
                globals: &globals,
            };
            let res =
                runner::execute_request_in(&ctx, &parsed.file_vars, &parsed.collection_auth, req)
                    .await?;
            serde_json::to_string_pretty(&res).map_err(|e| e.to_string())
        }
        "run_collection" => {
            let ws = resolve_workspace(args, cfg)?;
            let rel = args
                .get("rel_file")
                .and_then(|v| v.as_str())
                .ok_or("Missing required argument: rel_file")?;
            let active_env = args.get("active_env").and_then(|v| v.as_str());
            let report = collection_runner::run_collection_file(&ws, rel, active_env).await?;
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
        }
        "create_draft" => {
            require_writable(cfg, name)?;
            let ws = resolve_workspace(args, cfg)?;
            let draft_name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or("Missing required argument: name")?;
            let content = args
                .get("content")
                .and_then(|v| v.as_str())
                .ok_or("Missing required argument: content")?;
            let settings = workspace::load_app_settings();
            let drafts_dir = settings.drafts_dir.map(PathBuf::from);
            let path = workspace::save_draft(&ws, drafts_dir.as_deref(), draft_name, content)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "saved_draft": path.to_string_lossy() }).to_string())
        }
        "import_curl" => {
            let curl_cmd = args
                .get("curl_cmd")
                .and_then(|v| v.as_str())
                .ok_or("Missing required argument: curl_cmd")?;
            let http_text = curl::curl_to_http(curl_cmd).map_err(|e| e.to_string())?;
            if let Some(draft_name) = args.get("save_as_draft").and_then(|v| v.as_str()) {
                require_writable(cfg, name)?;
                let ws = resolve_workspace(args, cfg)?;
                let path = workspace::save_draft(&ws, None, draft_name, &http_text)
                    .map_err(|e| e.to_string())?;
                return Ok(json!({ "http": http_text, "saved_draft": path.to_string_lossy() }).to_string());
            }
            if let Some(target_col) = args.get("target_collection").and_then(|v| v.as_str()) {
                require_writable(cfg, name)?;
                let ws = resolve_workspace(args, cfg)?;
                let target_path = resolve_rel_path(&ws, target_col);
                let mut existing = fs::read_to_string(&target_path).unwrap_or_default();
                if !existing.is_empty() && !existing.ends_with('\n') {
                    existing.push('\n');
                }
                if !existing.is_empty() {
                    existing.push('\n');
                }
                existing.push_str(&http_text);
                if let Some(parent) = target_path.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::write(&target_path, existing).map_err(|e| e.to_string())?;
                return Ok(json!({ "http": http_text, "saved_collection": target_col }).to_string());
            }
            Ok(http_text)
        }
        "import_openapi" => {
            require_writable(cfg, name)?;
            let ws = resolve_workspace(args, cfg)?;
            let spec = args
                .get("spec")
                .and_then(|v| v.as_str())
                .ok_or("Missing required argument: spec")?;
            let files = openapi::import_openapi_spec(&ws, spec)?;
            serde_json::to_string_pretty(&json!({ "created_files": files }))
                .map_err(|e| e.to_string())
        }
        "record_app" => {
            require_writable(cfg, name)?;
            let request = recording::RecordRequest::from_json(&args.to_string())?;
            let report =
                recording::request_recording(&recording::socket_path(), &request).await?;
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn initializes_lists_tools_and_handles_notifications() {
        let cfg = ServerConfig::default();

        let init = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            &cfg,
        )
        .await
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "bid-hero-mcp");

        let notif = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &cfg,
        )
        .await;
        assert!(notif.is_none());

        let tools = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            &cfg,
        )
        .await
        .unwrap();
        let arr = tools["result"]["tools"].as_array().unwrap();
        assert!(arr.iter().any(|t| t["name"] == "run_request"));
        assert!(arr.iter().any(|t| t["name"] == "list_collections"));
        assert!(arr.iter().any(|t| t["name"] == "import_curl"));
        assert!(arr.iter().any(|t| t["name"] == "ui_snapshot"));
    }

    async fn call(name: &str, arguments: Value, cfg: &ServerConfig) -> (bool, String) {
        let line = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        });
        let result = handle_jsonrpc_line(&line.to_string(), cfg).await.unwrap()["result"].take();
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        (result["isError"].as_bool().unwrap(), text)
    }

    #[tokio::test]
    async fn record_app_is_listed_and_blocked_when_read_only() {
        let defs = tool_definitions();
        let tool = defs.as_array().unwrap().iter().find(|t| t["name"] == "record_app").unwrap();
        assert_eq!(tool["inputSchema"]["required"], json!(["steps"]));
        assert_eq!(tool["inputSchema"]["properties"]["live_hosts"]["type"], "array");

        let ro = ServerConfig { default_workspace: None, read_only: true };
        let (is_error, text) = call("record_app", json!({ "steps": [{ "action": "send" }] }), &ro).await;
        assert!(is_error && text.contains("--read-only"), "{text}");
    }

    #[tokio::test]
    async fn record_app_rejects_a_bad_script_before_contacting_the_app() {
        let cfg = ServerConfig::default();
        let (is_error, text) = call("record_app", json!({ "steps": [{ "action": "eval_js" }] }), &cfg).await;
        assert!(is_error && text.contains("eval_js"), "{text}");

        let script = json!({ "steps": [{ "action": "send" }], "live_hosts": ["*.example.com"] });
        let (is_error, text) = call("record_app", script, &cfg).await;
        assert!(is_error && text.contains("*.example.com"), "{text}");
    }

    #[tokio::test]
    async fn creates_draft_reads_collection_and_enforces_readonly() {
        let dir = std::env::temp_dir().join("bid_hero_mcp_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let rw_cfg = ServerConfig {
            default_workspace: Some(dir.clone()),
            read_only: false,
        };

        let call_curl = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "import_curl",
                "arguments": {
                    "curl_cmd": "curl -X POST https://example.com/items -d '{\"a\":1}'",
                    "save_as_draft": "test_item"
                }
            }
        });
        let resp = handle_jsonrpc_line(&call_curl.to_string(), &rw_cfg)
            .await
            .unwrap();
        assert_eq!(resp["result"]["isError"], false);

        let read_req = json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "read_collection",
                "arguments": { "rel_file": "test_item.http.tmp" }
            }
        });
        let read_resp = handle_jsonrpc_line(&read_req.to_string(), &rw_cfg)
            .await
            .unwrap();
        let text = read_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("https://example.com/items"));

        let ro_cfg = ServerConfig {
            default_workspace: Some(dir.clone()),
            read_only: true,
        };
        let blocked = handle_jsonrpc_line(&call_curl.to_string(), &ro_cfg)
            .await
            .unwrap();
        assert_eq!(blocked["result"]["isError"], true);

        let _ = fs::remove_dir_all(&dir);
    }
}
