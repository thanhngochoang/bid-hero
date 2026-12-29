//! Looking at and operating the running app's window by control code, for AI agents.
//!
//! Shares the local socket with [`crate::recording`]: `bid-hero-mcp` sends `{"ui": UiAction}` as
//! one JSON line and gets `{"ok": ...}` or `{"error": "..."}` back.

use crate::recording::exchange;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::Path, time::Duration};

/// Longer than any single request, so a slow one reports its own result.
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(120);

/// Codes name controls the app has marked. No JavaScript, no CSS selectors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiAction {
    /// The controls on screen and the layout problems found.
    List,
    /// The same, with a PNG of the window in `png_base64`.
    Snapshot {
        #[serde(default)]
        labels: bool,
    },
    Click { code: String },
    /// Right-click.
    Menu { code: String },
    Type { code: String, text: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    ui: UiAction,
}

impl UiAction {
    /// Read a line from the socket. `None` if it is not a UI action, but a recording script.
    pub fn from_line(line: &str) -> Result<Option<Self>, String> {
        let value: Value = serde_json::from_str(line).map_err(|e| format!("Invalid message: {e}"))?;
        if value.get("ui").is_none() {
            return Ok(None);
        }
        serde_json::from_value::<Envelope>(value)
            .map(|e| Some(e.ui))
            .map_err(|e| format!("Invalid UI action: {e}"))
    }
}

/// Ask the running app to do `action` and wait for the result.
pub async fn request_ui(socket: &Path, action: &UiAction) -> Result<Value, String> {
    let line = serde_json::to_string(&Envelope { ui: action.clone() }).map_err(|e| e.to_string())?;
    // The app gives up first; this only guards against it hanging.
    exchange(socket, line, ACTION_TIMEOUT + Duration::from_secs(10), "Allow agent control").await
}

/// Convert the page's CSS pixels to pixels of the image, so boxes match what the agent sees.
pub fn scale_boxes(report: &mut Value, scale: f64) {
    for list in ["elements", "issues"] {
        for item in report[list].as_array_mut().into_iter().flatten() {
            for side in ["x", "y", "w", "h"] {
                if let Some(n) = item[side].as_f64() {
                    item[side] = Value::from((n * scale).round() as i64);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tells_ui_actions_from_recording_scripts() {
        let line = r#"{"ui":{"action":"type","code":"req.url","text":"https://a.test"}}"#;
        assert_eq!(
            UiAction::from_line(line).unwrap(),
            Some(UiAction::Type { code: "req.url".into(), text: "https://a.test".into() })
        );
        assert_eq!(UiAction::from_line(r#"{"steps":[{"action":"send"}]}"#).unwrap(), None);
    }

    #[test]
    fn rejects_unknown_actions_and_fields() {
        for line in [
            r#"{"ui":{"action":"eval_js","code":"1"}}"#,
            r#"{"ui":{"action":"click","code":"a.b","selector":"button"}}"#,
            r#"{"ui":{"action":"list"},"steps":[]}"#,
            "not json",
        ] {
            assert!(UiAction::from_line(line).is_err(), "{line}");
        }
    }

    #[test]
    fn scales_boxes_and_leaves_the_rest() {
        let mut report = json!({
            "viewport": { "w": 800, "h": 600 },
            "elements": [{ "code": "req.send", "x": 10, "y": 20, "w": 33, "h": 5 }],
            "issues": [{ "kind": "page-overflow", "detail": "wide" }]
        });
        scale_boxes(&mut report, 1.5);
        assert_eq!(report["elements"][0], json!({ "code": "req.send", "x": 15, "y": 30, "w": 50, "h": 8 }));
        assert_eq!(report["issues"][0], json!({ "kind": "page-overflow", "detail": "wide" }));
        assert_eq!(report["viewport"]["w"], 800);
    }
}
