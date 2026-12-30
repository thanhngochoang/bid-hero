use http_client_core::{
    access::inside, collection_runner, curl, env, http_file, openapi, recording,
    runner::{self, Uploads}, workspace,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

mod cli;
mod load_cli;
mod record_cli;
mod ui_cli;

#[derive(Debug, Clone, Default)]
pub struct ServerConfig {
    pub default_workspace: Option<PathBuf>,
    pub read_only: bool,
    /// Hosts the user lets the `load_test` tool send to.
    pub load_hosts: Vec<String>,
    /// Used as a shell command. Its caller can read files anyway, so it may name any.
    pub in_shell: bool,
}

impl ServerConfig {
    fn from_env() -> Self {
        Self {
            default_workspace: std::env::var("BIDHERO_WORKSPACE")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from),
            read_only: matches!(
                std::env::var("BIDHERO_READ_ONLY").as_deref(),
                Ok("1" | "true" | "TRUE")
            ),
            load_hosts: load_cli::hosts_from_env(&std::env::var("BIDHERO_LOAD_HOSTS").unwrap_or_default()),
            in_shell: false,
        }
    }

    /// Apply the server options at the start of `args` and return the rest, which begins with
    /// the command if there is one.
    fn take_options<'a>(&mut self, mut args: &'a [String]) -> &'a [String] {
        loop {
            args = match args {
                [flag, dir, rest @ ..] if flag == "--workspace" => {
                    self.default_workspace = Some(PathBuf::from(dir));
                    rest
                }
                [flag, rest @ ..] if flag == "--read-only" => {
                    self.read_only = true;
                    rest
                }
                // MCP clients may pass options this version does not know.
                [flag, rest @ ..] if flag.starts_with("--") && flag != "--help" => rest,
                _ => return args,
            };
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cfg = ServerConfig::from_env();
    let command = cfg.take_options(&args);
    if let Some(name) = command.first() {
        std::process::exit(run_command(name, command, cfg).await);
    }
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

async fn run_command(name: &str, args: &[String], cfg: ServerConfig) -> i32 {
    let uses_app = name == "record" || (name == "ui" && args.get(1).is_some_and(|a| a != "list"));
    if uses_app && cfg.read_only {
        eprintln!("'{name}' is disabled in --read-only mode");
        return 1;
    }
    match name {
        "help" | "--help" | "-h" => {
            println!("{}", cli::USAGE);
            0
        }
        "load" => load_cli::run(&args[1..], cfg).await,
        "record" => record_cli::run(&args[1..]).await,
        "ui" | "snapshot" => ui_cli::run(args).await,
        _ => cli::run(args, cfg).await,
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
    tools.push(load_cli::tool_definition());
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
            "description": "Record the running BidHero window as an animated WebP while it plays a script. Requests go to a local mock server, except to hosts listed in live_hosts. Needs the macOS app open with Settings > Allow recording turned on. Records the workspace that is open in the app, or the one in workspace, for at most 60 seconds. The app may first ask the user about the workspace or the output folder, so tell them to look at it.",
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
                    "workspace": { "type": "string", "description": "Absolute path of a folder to open for this recording only (default: the workspace open in the app). The user has to agree in a dialog." },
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
        // A server started for one project stays in it.
        return match &cfg.default_workspace {
            Some(own) => inside(own, &absolute(Path::new(p))?),
            None => Ok(PathBuf::from(p)),
        };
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

/// `inside` reads a relative path from the workspace; here it starts at the current folder.
fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| e.to_string())
}

/// The collection file that `file` names. An MCP client gets only those in the workspace and the
/// drafts folder, so not the private environment files.
fn collection_file(ws: &Path, file: &str, cfg: &ServerConfig) -> Result<PathBuf, String> {
    let path = Path::new(file);
    if cfg.in_shell {
        return Ok(ws.join(path));
    }
    let found = inside(ws, path).or_else(|e| match drafts_dir() {
        Some(drafts) if path.is_absolute() => inside(&drafts, path).map_err(|_| e),
        _ => Err(e),
    })?;
    let name = found.to_string_lossy().to_lowercase();
    if [".http", ".http.tmp", ".bru"].iter().any(|kind| name.ends_with(kind)) {
        return Ok(ws.join(path));
    }
    Err(format!("{file} is not a .http, .http.tmp, or .bru file"))
}

/// What requests may upload. An MCP client could otherwise send any file to any server.
fn uploads(ws: Option<&Path>, cfg: &ServerConfig) -> Uploads {
    match ws {
        _ if cfg.in_shell => Uploads::Anywhere,
        Some(ws) => Uploads::Inside(ws.to_path_buf()),
        None => Uploads::Nowhere,
    }
}

fn read_file(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))
}

/// The drafts folder chosen in Settings, if any.
fn drafts_dir() -> Option<PathBuf> {
    workspace::load_app_settings().drafts_dir.map(PathBuf::from)
}

fn read_only_error(tool: &str) -> String {
    format!("Tool '{tool}' is disabled in --read-only mode")
}

fn require_writable(cfg: &ServerConfig, tool: &str) -> Result<(), String> {
    if cfg.read_only {
        Err(read_only_error(tool))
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
            let tree = workspace::get_workspace_tree(&ws, drafts_dir().as_deref())
                .map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&tree).map_err(|e| e.to_string())
        }
        "read_collection" => {
            let ws = resolve_workspace(args, cfg)?;
            let rel = args
                .get("rel_file")
                .and_then(|v| v.as_str())
                .ok_or("Missing required argument: rel_file")?;
            let content = read_file(&collection_file(&ws, rel, cfg)?)?;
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
                let full = collection_file(ws_path, rel, cfg)?;
                let raw = read_file(&full)?;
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
                uploads: &uploads(ws.as_deref(), cfg),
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
            collection_file(&ws, rel, cfg)?;
            let uploads = uploads(Some(&ws), cfg);
            let report = collection_runner::run_collection_file_with(&ws, rel, active_env, &uploads).await?;
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
        }
        "load_test" => load_cli::call_tool(args, cfg).await,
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
            let path = workspace::save_draft(&ws, drafts_dir().as_deref(), draft_name, content)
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
                let path = workspace::save_draft(&ws, drafts_dir().as_deref(), draft_name, &http_text)
                    .map_err(|e| e.to_string())?;
                return Ok(json!({ "http": http_text, "saved_draft": path.to_string_lossy() }).to_string());
            }
            if let Some(target_col) = args.get("target_collection").and_then(|v| v.as_str()) {
                require_writable(cfg, name)?;
                let ws = resolve_workspace(args, cfg)?;
                if !target_col.ends_with(".http") {
                    return Err("target_collection must be a .http file".into());
                }
                let target_path = inside(&ws, Path::new(target_col))?;
                let mut existing = if target_path.exists() {
                    read_file(&target_path)?
                } else {
                    String::new()
                };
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

        let ro = ServerConfig { read_only: true, ..Default::default() };
        let (is_error, text) = call("record_app", json!({ "steps": [{ "action": "send" }] }), &ro).await;
        assert!(is_error && text.contains("--read-only"), "{text}");
    }

    #[tokio::test]
    async fn files_are_written_only_inside_the_workspace() {
        let dir = std::env::temp_dir().join(format!("bid_hero_mcp_write_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("ws/sub")).unwrap();
        fs::write(dir.join("rc"), "original\n").unwrap();
        let outside = dir.join("outside.http").display().to_string();
        let cfg = ServerConfig { default_workspace: Some(dir.join("ws")), ..Default::default() };
        let curl = |more: Value| {
            let mut args = json!({ "curl_cmd": "curl https://example.com" });
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            args
        };
        let refused = [
            ("import_curl", curl(json!({ "target_collection": dir.join("rc") }))),
            ("import_curl", curl(json!({ "target_collection": "../rc" }))),
            ("import_curl", curl(json!({ "target_collection": outside }))),
            ("import_curl", curl(json!({ "target_collection": "../outside.http" }))),
            ("import_curl", curl(json!({ "target_collection": "run.sh" }))),
            ("import_curl", curl(json!({ "target_collection": ".git/a.http" }))),
            ("import_curl", curl(json!({ "save_as_draft": "../outside" }))),
            ("create_draft", json!({ "name": dir.join("outside"), "content": "x" })),
            ("create_draft", json!({ "name": "../outside", "content": "x" })),
            // Another folder than the one given with --workspace.
            ("create_draft", json!({ "name": "a", "content": "x", "workspace_path": dir })),
            ("import_openapi", json!({ "spec": "{}", "workspace_path": dir })),
            ("list_collections", json!({ "workspace_path": dir.join("ws/..") })),
        ];
        for (tool, args) in refused {
            let (is_error, text) = call(tool, args.clone(), &cfg).await;
            assert!(is_error, "{tool} {args}: {text}");
        }
        assert_eq!(fs::read_to_string(dir.join("rc")).unwrap(), "original\n");
        let mut left: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["rc", "ws"]);

        for (tool, args) in [
            ("import_curl", curl(json!({ "target_collection": "new/a.http" }))),
            ("import_curl", curl(json!({ "target_collection": dir.join("ws/b.http") }))),
            ("create_draft", json!({ "name": "deep/draft", "content": "x" })),
            ("create_draft", json!({ "name": "c", "content": "x", "workspace_path": dir.join("ws/sub") })),
        ] {
            let (is_error, text) = call(tool, args.clone(), &cfg).await;
            assert!(!is_error, "{tool} {args}: {text}");
        }
        for file in ["new/a.http", "b.http", "sub/c.http.tmp"] {
            assert!(dir.join("ws").join(file).exists(), "{file}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn files_are_read_only_inside_the_workspace() {
        use std::io::{Read, Write};
        let dir = std::env::temp_dir().join(format!("bid_hero_mcp_read_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("ws")).unwrap();
        // Takes one request after the other and keeps what it got.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let got = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let log = got.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let (mut socket, mut chunk) = (socket.unwrap(), [0; 65536]);
                socket.set_read_timeout(Some(std::time::Duration::from_millis(100))).unwrap();
                while let Ok(n @ 1..) = socket.read(&mut chunk) {
                    log.lock().unwrap().push_str(&String::from_utf8_lossy(&chunk[..n]));
                }
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
            }
        });
        let upload = |file: &str| {
            format!(
                "### Up\nPOST {url}/up\nContent-Type: multipart/form-data; boundary=B\n\n--B\nContent-Disposition: form-data; name=\"f\"\n\n< {file}\n--B--\n"
            )
        };
        let write = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
        let secret = r#"{"dev":{"password":"PRIVATE"}}"#;
        write("ws/http-client.private.env.json", secret);
        write("ws/.env", "PRIVATE");
        write("ws/a.http", &format!("### A\nGET {url}/a\n"));
        write("ws/pic.txt", "PICTURE");
        write("outside.http", &format!("### PRIVATE\nGET {url}/PRIVATE\n"));
        write("outside.txt", "PRIVATE");
        let outside = dir.join("outside.txt").display().to_string();
        write("ws/up.http", &upload(&outside));
        #[cfg(unix)]
        std::os::unix::fs::symlink("http-client.private.env.json", dir.join("ws/link.http")).unwrap();
        let cfg = ServerConfig { default_workspace: Some(dir.join("ws")), ..Default::default() };

        for file in ["http-client.private.env.json", ".env", "../outside.http", "link.http", dir.join("outside.http").to_str().unwrap()] {
            for tool in ["read_collection", "run_request", "run_collection", "load_test"] {
                let (is_error, text) = call(tool, json!({ "rel_file": file }), &cfg).await;
                assert!(is_error && !text.contains("PRIVATE"), "{tool} {file}: {text}");
            }
        }
        for file in [outside.as_str(), "../outside.txt", "http-client.private.env.json", ".env"] {
            let (is_error, text) = call("run_request", json!({ "http_content": upload(file) }), &cfg).await;
            assert!(is_error, "{file}: {text}");
        }
        let (_, text) = call("run_collection", json!({ "rel_file": "up.http" }), &cfg).await;
        assert!(text.contains("\"failed\": 1"), "{text}");
        let (_, text) = call("load_test", json!({ "rel_file": "up.http", "users": 1, "duration_s": 1 }), &cfg).await;
        assert!(text.contains("\"passed\": false"), "{text}");
        // A workspace that is refused does not lift the limit.
        let args = json!({ "http_content": upload(&outside), "workspace_path": dir });
        assert!(call("run_request", args, &cfg).await.0);
        assert!(!got.lock().unwrap().contains("PRIVATE"));

        for args in [json!({ "rel_file": "a.http" }), json!({ "rel_file": dir.join("ws/a.http") }), json!({ "http_content": upload("pic.txt") })] {
            let (is_error, text) = call("run_request", args.clone(), &cfg).await;
            assert!(!is_error, "{args}: {text}");
        }
        assert!(got.lock().unwrap().contains("PICTURE"));
        // In a shell the user names the files.
        let args = ["run".to_string(), dir.join("ws/up.http").display().to_string()];
        assert_eq!(cli::run(&args, cfg.clone()).await, 0);
        assert!(got.lock().unwrap().contains("PRIVATE"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn load_test_stays_within_its_limits() {
        let dir = std::env::temp_dir().join(format!("bid_hero_mcp_load_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("here.http"), "### A\nGET http://127.0.0.1:9/a\n").unwrap();
        fs::write(dir.join("far.http"), "### A\nGET https://api.example.com/a\n").unwrap();
        fs::write(dir.join("long.http"), "# @load duration = 5m\n\n### A\nGET http://127.0.0.1:9/a\n").unwrap();
        let cfg = ServerConfig { default_workspace: Some(dir.clone()), ..Default::default() };
        let allowed = ServerConfig { load_hosts: load_cli::hosts_from_env(" api.example.com, "), ..cfg.clone() };
        let read_only = ServerConfig { read_only: true, ..cfg.clone() };

        let cases = [
            (&cfg, json!({ "rel_file": "far.http" }), "BIDHERO_LOAD_HOSTS"),
            (&cfg, json!({ "rel_file": "far.http", "allow_hosts": ["api.example.com"] }), "BIDHERO_LOAD_HOSTS"),
            // Passes the host check, so it fails on the next one. Nothing is sent.
            (&allowed, json!({ "rel_file": "far.http", "users": 101 }), "at most 100 users"),
            (&cfg, json!({ "rel_file": "here.http", "duration_s": 50, "ramp_s": 11 }), "at most 100 users"),
            (&cfg, json!({ "rel_file": "long.http" }), "at most 100 users"),
            (&cfg, json!({ "rel_file": "here.http", "users": -1 }), "users must be"),
            (&read_only, json!({ "rel_file": "here.http" }), "--read-only"),
        ];
        for (cfg, args, expected) in cases {
            let (is_error, text) = call("load_test", args.clone(), cfg).await;
            assert!(is_error && text.contains(expected), "{args}: {text}");
        }

        let args = json!({ "rel_file": "here.http", "users": 1, "duration_s": 1 });
        let (is_error, text) = call("load_test", args, &cfg).await;
        let report: Value = serde_json::from_str(&text).expect(&text);
        assert!(!is_error);
        assert_eq!((&report["passed"], &report["failures"][0]["kind"]), (&json!(false), &json!("connection failed")));
        let _ = fs::remove_dir_all(&dir);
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
            ..Default::default()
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
            ..Default::default()
        };
        let blocked = handle_jsonrpc_line(&call_curl.to_string(), &ro_cfg)
            .await
            .unwrap();
        assert_eq!(blocked["result"]["isError"], true);

        let _ = fs::remove_dir_all(&dir);
    }
}
