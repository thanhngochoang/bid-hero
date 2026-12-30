//! The MCP tools as shell commands, for use without an MCP client. Each command runs the same
//! tool as the server does. `load`, `record`, `snapshot`, and `ui` have their own modules.

use crate::{dispatch_tool, drafts_dir, ServerConfig};
use http_client_core::openapi;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

pub const USAGE: &str = "Usage:
  bid-hero-mcp workspaces                          Workspaces saved in the app
  bid-hero-mcp list                                Collections and drafts
  bid-hero-mcp show <file.http>                    Requests in a collection
  bid-hero-mcp envs                                Environment names
  bid-hero-mcp run <file.http | -> [--index <n>] [--env <name>]
  bid-hero-mcp run <file.http> --all [--env <name>]
  bid-hero-mcp load <file.http> [options]          Load test: many users at once
      --users <n> --duration <60s> --ramp <10s> --timeout <30s> --index <n> --env <name>
      --max-p95 <ms> --max-errors <percent>        Limits for a pass
      --allow-host <host>                          Needed for hosts other than this computer
      --json                                       Full result as JSON
  bid-hero-mcp draft <name> <file | ->             Save a new draft
  bid-hero-mcp import-curl <command | -> [--draft <name> | --to <file.http>]
  bid-hero-mcp import-openapi <spec-file | ->      Create collections from a spec

  bid-hero-mcp record <script.json | -> [--out <file.webp>] [--fps <1-15>]
  bid-hero-mcp snapshot --out <new-file.png> [--labels]
  bid-hero-mcp ui list | click <code> | menu <code> | type <code> <text>

Options for all commands:
  --workspace <folder>   Default: BIDHERO_WORKSPACE, then the current folder
  --read-only            Refuse commands that change files or use the app

'-' reads standard input. Collection files are relative to the workspace.
`run` and `load` really send the requests. Exit code: 0 done, 1 failed, 2 wrong usage.
Without a command, it runs as an MCP server on standard input and output.";

#[derive(Debug, Default)]
struct Options {
    positional: Vec<String>,
    index: Option<u64>,
    all: bool,
    env: Option<String>,
    draft: Option<String>,
    to: Option<String>,
}

/// Returns the process exit code: 0 done, 1 failed, 2 wrong usage.
pub async fn run(args: &[String], mut cfg: ServerConfig) -> i32 {
    cfg.in_shell = true;
    let call = match parse(args, &mut cfg) {
        Ok(call) => call,
        Err(e) => {
            eprintln!("{e}\nRun `bid-hero-mcp --help` for usage.");
            return 2;
        }
    };
    let result = match refuse_overwrite(&call, &cfg) {
        Ok(()) => dispatch_tool(call.0, &call.1, &cfg).await,
        Err(e) => Err(e),
    };
    match result {
        Ok(text) => {
            // Not println!, which panics when a reader such as `head` stops early.
            let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
            i32::from(!succeeded(call.0, &text))
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// The tool to call and its arguments.
fn parse(args: &[String], cfg: &mut ServerConfig) -> Result<(&'static str, Value), String> {
    let (command, rest) = args.split_first().ok_or("No command")?;
    let allowed: &[&str] = match command.as_str() {
        "workspaces" | "list" | "show" | "envs" | "draft" | "import-openapi" => &[],
        "run" => &["--index", "--all", "--env"],
        "import-curl" => &["--draft", "--to"],
        other => return Err(format!("Unknown command '{other}'")),
    };
    let opts = parse_options(rest, allowed, cfg)?;
    let workspace = match &cfg.default_workspace {
        Some(dir) => dir.clone(),
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    if !workspace.is_dir() {
        return Err(format!("No such workspace folder: {}", workspace.display()));
    }
    cfg.default_workspace = Some(workspace);

    let words: Vec<&str> = opts.positional.iter().map(String::as_str).collect();
    Ok(match (command.as_str(), words.as_slice()) {
        ("workspaces", []) => ("list_workspaces", json!({})),
        ("list", []) => ("list_collections", json!({})),
        ("envs", []) => ("list_environments", json!({})),
        ("show", [file]) => ("read_collection", json!({ "rel_file": file })),
        ("run", ["-"]) if opts.all => return Err("--all needs a file".into()),
        ("run", [_]) if opts.all && opts.index.is_some() => {
            return Err("Use either --all or --index".into())
        }
        ("run", [file]) if opts.all => {
            ("run_collection", json!({ "rel_file": file, "active_env": opts.env }))
        }
        ("run", [file]) => {
            let mut call = json!({ "request_index": opts.index.unwrap_or(0), "active_env": opts.env });
            if *file == "-" {
                call["http_content"] = read_input("-")?.into();
            } else {
                call["rel_file"] = (*file).into();
            }
            ("run_request", call)
        }
        ("draft", [name, source]) => {
            ("create_draft", json!({ "name": name, "content": read_input(source)? }))
        }
        ("import-curl", [curl]) => {
            if opts.draft.is_some() && opts.to.is_some() {
                return Err("Use either --draft or --to".into());
            }
            if opts.to.as_ref().is_some_and(|to| !to.ends_with(".http")) {
                return Err("--to must be a .http file".into());
            }
            let curl = if *curl == "-" { read_input("-")? } else { curl.to_string() };
            let call = json!({ "curl_cmd": curl, "save_as_draft": opts.draft, "target_collection": opts.to });
            ("import_curl", call)
        }
        ("import-openapi", [source]) => ("import_openapi", json!({ "spec": read_input(source)? })),
        _ => return Err(format!("Wrong arguments for '{command}'")),
    })
}

fn parse_options(args: &[String], allowed: &[&str], cfg: &mut ServerConfig) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--workspace" => cfg.default_workspace = Some(value()?.into()),
            "--read-only" => cfg.read_only = true,
            flag if flag.starts_with("--") && !allowed.contains(&flag) => {
                return Err(format!("Unexpected option {flag}"))
            }
            "--all" => opts.all = true,
            "--env" => opts.env = Some(value()?),
            "--draft" => opts.draft = Some(value()?),
            "--to" => opts.to = Some(value()?),
            "--index" => {
                let v = value()?;
                opts.index = Some(v.parse().map_err(|_| format!("--index must be 0 or more, not '{v}'"))?);
            }
            _ => opts.positional.push(arg.clone()),
        }
    }
    Ok(opts)
}

fn read_input(source: &str) -> Result<String, String> {
    if source == "-" {
        return std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string());
    }
    std::fs::read_to_string(source).map_err(|e| format!("Cannot read {source}: {e}"))
}

/// Creating a draft or importing a spec replaces files of the same name, so stop before that.
fn refuse_overwrite((tool, args): &(&str, Value), cfg: &ServerConfig) -> Result<(), String> {
    let Some(ws) = cfg.default_workspace.as_deref().filter(|_| !cfg.read_only) else {
        return Ok(());
    };
    let draft = args["name"].as_str().or(args["save_as_draft"].as_str());
    let files: Vec<PathBuf> = match (*tool, draft) {
        ("import_openapi", _) => spec_files(args["spec"].as_str().unwrap_or_default())?
            .iter()
            .map(|f| ws.join(f))
            .collect(),
        (_, Some(name)) => {
            let dir = drafts_dir().unwrap_or(ws.to_path_buf());
            vec![dir.join(format!("{}.http.tmp", name.trim_end_matches(".http.tmp")))]
        }
        _ => return Ok(()),
    };
    let taken: Vec<String> = files.iter().filter(|f| f.symlink_metadata().is_ok()).map(|f| shown(f, ws)).collect();
    if taken.is_empty() {
        return Ok(());
    }
    Err(format!("Nothing was written: {} already exists", taken.join(", ")))
}

fn shown(file: &Path, ws: &Path) -> String {
    file.strip_prefix(ws).unwrap_or(file).display().to_string()
}

/// The files an import would create, found by importing into an empty folder.
fn spec_files(spec: &str) -> Result<Vec<String>, String> {
    let dir = std::env::temp_dir().join(format!("bidhero-import-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let files = openapi::import_openapi_spec(&dir, spec);
    let _ = std::fs::remove_dir_all(&dir);
    files
}

/// Same rule as the Collection Runner: a status of 400 or more, or a failed test, is a failure.
fn succeeded(tool: &str, output: &str) -> bool {
    let Ok(report) = serde_json::from_str::<Value>(output) else {
        return true;
    };
    match tool {
        "run_request" => {
            let tests = report["assertions"].as_array();
            report["status"].as_u64().is_some_and(|s| s < 400)
                && tests.is_none_or(|t| t.iter().all(|a| a["passed"] == json!(true)))
        }
        "run_collection" => report["failed"] == json!(0),
        _ => true,
    }
}
