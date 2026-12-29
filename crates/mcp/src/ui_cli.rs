//! Seeing and operating the BidHero window by control code: `bid-hero-mcp snapshot` and
//! `bid-hero-mcp ui`, and the `ui_snapshot` and `ui_action` tools.

use base64::{engine::general_purpose::STANDARD, Engine};
use http_client_core::{
    recording::socket_path,
    ui_control::{request_ui, UiAction},
};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

const USAGE: &str = "Usage:
  bid-hero-mcp snapshot --out <new-file.png> [--labels]
  bid-hero-mcp ui list
  bid-hero-mcp ui click <code>
  bid-hero-mcp ui menu <code>
  bid-hero-mcp ui type <code> <text>";

/// Returns the process exit code: 0 done, 1 failed, 2 wrong usage.
pub async fn run(args: &[String]) -> i32 {
    let (action, out) = match parse(args) {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    match perform(&action, out.as_deref()).await {
        Ok(report) => {
            println!("{}", to_lines(&report));
            i32::from(has_errors(&report))
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

async fn perform(action: &UiAction, out: Option<&Path>) -> Result<Value, String> {
    if let Some(path) = out {
        // `symlink_metadata` also catches a dangling symlink.
        if path.symlink_metadata().is_ok() {
            return Err(format!("{} already exists", path.display()));
        }
    }
    let mut report = request_ui(&socket_path(), action).await?;
    if let Some(path) = out {
        let png = take_png(&mut report)?;
        let bytes = STANDARD.decode(png).map_err(|e| e.to_string())?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| f.write_all(&bytes))
            .map_err(|e| format!("Could not save {}: {e}", path.display()))?;
        report["image"]["path"] = path.to_string_lossy().into();
    }
    Ok(report)
}

fn parse(args: &[String]) -> Result<(UiAction, Option<PathBuf>), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let action = match args.as_slice() {
        ["snapshot", rest @ ..] => return parse_snapshot(rest),
        ["ui", "list"] => UiAction::List,
        ["ui", "click", code] => UiAction::Click { code: code.to_string() },
        ["ui", "menu", code] => UiAction::Menu { code: code.to_string() },
        ["ui", "type", code, text] => UiAction::Type { code: code.to_string(), text: text.to_string() },
        _ => return Err(USAGE.into()),
    };
    Ok((action, None))
}

fn parse_snapshot(args: &[&str]) -> Result<(UiAction, Option<PathBuf>), String> {
    let (mut out, mut labels) = (None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--labels" => labels = true,
            "--out" => out = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            other => return Err(format!("Unexpected argument {other}\n{USAGE}")),
        }
    }
    let out = out.ok_or(USAGE)?;
    if !out.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        return Err(format!("--out must end in .png: {}", out.display()));
    }
    Ok((UiAction::Snapshot { labels }, Some(out)))
}

fn take_png(report: &mut Value) -> Result<String, String> {
    match report.as_object_mut().and_then(|r| r.remove("png_base64")) {
        Some(Value::String(png)) => Ok(png),
        _ => Err("BidHero sent no image".into()),
    }
}

fn has_errors(report: &Value) -> bool {
    report["errors"].as_array().is_some_and(|e| !e.is_empty())
}

/// JSON with one control or issue per line: a full window has over a hundred.
fn to_lines(report: &Value) -> String {
    let Some(fields) = report.as_object() else {
        return report.to_string();
    };
    let fields: Vec<String> = fields
        .iter()
        .map(|(key, value)| match value.as_array() {
            Some(items) if !items.is_empty() => {
                let items: Vec<String> = items.iter().map(|i| format!("    {i}")).collect();
                format!("  {}: [\n{}\n  ]", json!(key), items.join(",\n"))
            }
            _ => format!("  {}: {value}", json!(key)),
        })
        .collect();
    format!("{{\n{}\n}}", fields.join(",\n"))
}

pub fn tool_definitions() -> [Value; 2] {
    [
        json!({
            "name": "ui_snapshot",
            "description": "See the open BidHero window: a PNG, every control on screen with its code and state, and layout problems found (covered, cut off, or overflowing). Boxes are in image pixels. Values from private environment files are masked. Needs the macOS app open with Settings > Allow agent control turned on.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "labels": { "type": "boolean", "description": "Draw each control's code on the image (default false)." },
                    "image": { "type": "boolean", "description": "Set to false for the control list only (default true)." }
                }
            }
        }),
        json!({
            "name": "ui_action",
            "description": "Use one control in the open BidHero window by its code from ui_snapshot, and wait until the app is done. This is the real app: req.send sends a real request and req.save writes the file. Deleting, closing a workspace, Git changes, saving settings, and file dialogs are left to the user.",
            "inputSchema": {
                "type": "object",
                "required": ["action", "code"],
                "properties": {
                    "action": { "type": "string", "enum": ["click", "menu", "type"], "description": "menu opens the right-click menu; type replaces a field's text or picks a list option." },
                    "code": { "type": "string", "description": "For example req.send or tree.open:users.http#0." },
                    "text": { "type": "string", "description": "For type only." }
                }
            }
        }),
    ]
}

/// Run a tool and return its MCP content. `None` if `name` is not one of these tools.
pub async fn call_tool(name: &str, args: &Value, read_only: bool) -> Option<Result<Vec<Value>, String>> {
    let action = match name {
        "ui_snapshot" if args["image"] == json!(false) => Ok(UiAction::List),
        "ui_snapshot" => Ok(UiAction::Snapshot { labels: args["labels"] == json!(true) }),
        "ui_action" if read_only => Err("Tool 'ui_action' is disabled in --read-only mode".to_string()),
        "ui_action" => parse_action(args),
        _ => return None,
    };
    Some(match action {
        Ok(action) => run_tool(&action).await,
        Err(e) => Err(e),
    })
}

fn parse_action(args: &Value) -> Result<UiAction, String> {
    match serde_json::from_value(args.clone()) {
        Ok(action @ (UiAction::Click { .. } | UiAction::Menu { .. } | UiAction::Type { .. })) => Ok(action),
        Ok(_) => Err("action must be click, menu, or type".into()),
        Err(e) => Err(format!("Invalid UI action: {e}")),
    }
}

async fn run_tool(action: &UiAction) -> Result<Vec<Value>, String> {
    let mut report = request_ui(&socket_path(), action).await?;
    let mut content = Vec::new();
    if matches!(action, UiAction::Snapshot { .. }) {
        let png = take_png(&mut report)?;
        content.push(json!({ "type": "image", "data": png, "mimeType": "image/png" }));
    }
    let text = to_lines(&report);
    if has_errors(&report) {
        return Err(text);
    }
    content.push(json!({ "type": "text", "text": text }));
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<(UiAction, Option<PathBuf>), String> {
        parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn reads_the_documented_commands() {
        assert_eq!(parsed(&["ui", "click", "req.send"]).unwrap().0, UiAction::Click { code: "req.send".into() });
        let typed = UiAction::Type { code: "req.url".into(), text: "--labels".into() };
        assert_eq!(parsed(&["ui", "type", "req.url", "--labels"]).unwrap().0, typed);
        let (action, out) = parsed(&["snapshot", "--labels", "--out", "a.png"]).unwrap();
        assert_eq!((action, out), (UiAction::Snapshot { labels: true }, Some("a.png".into())));
    }

    #[test]
    fn wrong_arguments_are_reported() {
        for args in [&["ui"][..], &["ui", "click"], &["ui", "type", "req.url"], &["snapshot"], &["snapshot", "--out"]] {
            assert!(parsed(args).unwrap_err().contains("Usage"), "{args:?}");
        }
        assert!(parsed(&["snapshot", "--out", "a.jpg"]).unwrap_err().contains(".png"));
    }

    #[test]
    fn lists_one_control_per_line_as_valid_json() {
        let report = json!({ "elements": [{ "code": "a.b" }, { "code": "c.d" }], "issues": [], "image": { "w": 1 } });
        let text = to_lines(&report);
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), report);
        assert!(text.contains("\n    {\"code\":\"c.d\"}\n"), "{text}");
    }

    #[tokio::test]
    async fn read_only_blocks_actions_and_bad_ones_never_reach_the_app() {
        let click = json!({ "action": "click", "code": "req.save" });
        assert!(call_tool("ui_action", &click, true).await.unwrap().unwrap_err().contains("--read-only"));
        for bad in [json!({ "action": "list" }), json!({ "action": "click" }), json!({ "action": "eval", "code": "x" })] {
            let err = call_tool("ui_action", &bad, false).await.unwrap().unwrap_err();
            assert!(!err.contains("Cannot reach"), "{err}");
        }
        assert!(call_tool("run_request", &json!({}), false).await.is_none());
    }
}
