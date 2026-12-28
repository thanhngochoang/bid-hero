//! Script format, limits, and the local socket protocol for recording the BidHero window.
//!
//! The desktop app does the recording; `bid-hero-mcp` sends it a [`RecordRequest`] as one JSON
//! line and gets one JSON line back: `{"ok": RecordReport}` or `{"error": "..."}`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_FPS: u32 = 8;
pub const MAX_FPS: u32 = 15;
pub const MAX_DURATION_MS: u64 = 60_000;
pub const MAX_STEPS: usize = 100;

pub const TABS: [&str; 10] = [
    "params", "auth", "headers", "body", "vars", "tests",
    "response_body", "response_headers", "response_tests", "request_preview",
];
pub const THEMES: [&str; 3] = ["dark", "midnight", "light"];

/// One scripted action. The set is closed on purpose: no JavaScript, no CSS selectors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    OpenRequest {
        file: String,
        #[serde(default)]
        index: usize,
    },
    SetUrl { url: String },
    SetBody { body: String },
    SelectTab { tab: String },
    Send,
    RunCollection { file: String },
    SetTheme { theme: String },
    Wait { ms: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordRequest {
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    /// Hosts whose requests are really sent. Everything else goes to the mock server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live_hosts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepOutcome {
    pub index: usize,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordReport {
    pub output_path: PathBuf,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub frames: usize,
    /// False when a step failed; the file then holds what was recorded up to that point.
    pub completed: bool,
    pub steps: Vec<StepOutcome>,
    /// Hosts that were allowed to answer for real. Empty when everything was mocked.
    #[serde(default)]
    pub live_hosts: Vec<String>,
}

impl RecordRequest {
    /// Parse and validate a script.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut req: Self =
            serde_json::from_str(text).map_err(|e| format!("Invalid recording script: {e}"))?;
        req.validate()?;
        req.live_hosts.iter_mut().for_each(|h| h.make_ascii_lowercase());
        Ok(req)
    }

    pub fn fps(&self) -> u32 {
        self.fps.unwrap_or(DEFAULT_FPS)
    }

    /// Refuse a script that names live hosts unless the user allows live requests.
    pub fn require_live_allowed(&self, allowed: bool) -> Result<(), String> {
        if allowed || self.live_hosts.is_empty() {
            return Ok(());
        }
        Err(format!(
            "This script sends real requests to {}. Turn on Settings > Allow live requests while \
             recording, or remove live_hosts.",
            self.live_hosts.join(", ")
        ))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err("A recording needs at least one step".into());
        }
        if self.steps.len() > MAX_STEPS {
            return Err(format!("A recording can have at most {MAX_STEPS} steps"));
        }
        if !(1..=MAX_FPS).contains(&self.fps()) {
            return Err(format!("fps must be between 1 and {MAX_FPS}"));
        }
        if let Some(host) = self.live_hosts.iter().find(|h| !is_plain_host(h)) {
            return Err(format!(
                "Invalid live_hosts entry '{host}': use a plain host name such as \
                 api.example.com, without a scheme, port, path or wildcard"
            ));
        }
        let mut waited = 0u64;
        for step in &self.steps {
            match step {
                Step::Wait { ms } => waited = waited.saturating_add(*ms),
                Step::SelectTab { tab } if !TABS.contains(&tab.as_str()) => {
                    return Err(format!("Unknown tab '{tab}'. Use one of: {}", TABS.join(", ")));
                }
                Step::SetTheme { theme } if !THEMES.contains(&theme.as_str()) => {
                    return Err(format!("Unknown theme '{theme}'. Use one of: {}", THEMES.join(", ")));
                }
                _ => {}
            }
        }
        if waited > MAX_DURATION_MS {
            return Err(format!(
                "A recording can last at most {} seconds",
                MAX_DURATION_MS / 1000
            ));
        }
        Ok(())
    }
}

/// ASCII host names and IPv4 addresses, matched exactly. International names must be given in
/// their `xn--` form, the form requests use.
fn is_plain_host(host: &str) -> bool {
    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// Where the recording goes: `requested`, or a timestamped file in `default_dir`.
/// Never an existing file.
pub fn resolve_output_path(requested: Option<&Path>, default_dir: &Path) -> Result<PathBuf, String> {
    let path = match requested {
        Some(p) => p.to_path_buf(),
        None => default_dir.join(format!(
            "bidhero-{}.webp",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
        )),
    };
    if !path.is_absolute() {
        return Err(format!("output_path must be absolute: {}", path.display()));
    }
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("webp")) {
        return Err(format!("output_path must end in .webp: {}", path.display()));
    }
    if !path.parent().is_some_and(Path::is_dir) {
        return Err(format!("The folder for {} does not exist", path.display()));
    }
    // `symlink_metadata` also catches a dangling symlink, which `exists` would miss.
    if path.symlink_metadata().is_ok() {
        return Err(format!("{} already exists", path.display()));
    }
    Ok(path)
}

/// The socket the desktop app listens on while "Allow recording" is on.
pub fn socket_path() -> PathBuf {
    crate::workspace::config_dir().join("record.sock")
}

/// Ask the running app to record `req` and wait for the result.
#[cfg(unix)]
pub async fn request_recording(socket: &Path, req: &RecordRequest) -> Result<RecordReport, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Reply {
        Ok(RecordReport),
        Error(String),
    }

    req.validate()?;
    let stream = tokio::net::UnixStream::connect(socket).await.map_err(|e| {
        format!(
            "Cannot reach BidHero ({e}). Open the app and turn on Settings > Allow recording."
        )
    })?;
    let (read, mut write) = stream.into_split();
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    write.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;

    // The app enforces the duration cap; this only guards against it hanging.
    let limit = std::time::Duration::from_millis(MAX_DURATION_MS * 2);
    let reply = tokio::time::timeout(limit, BufReader::new(read).lines().next_line())
        .await
        .map_err(|_| "BidHero did not finish the recording in time".to_string())?
        .map_err(|e| e.to_string())?
        .ok_or("BidHero closed the connection before finishing the recording")?;
    match serde_json::from_str(&reply).map_err(|e| format!("Unexpected reply from BidHero: {e}"))? {
        Reply::Ok(report) => Ok(report),
        Reply::Error(message) => Err(message),
    }
}

#[cfg(not(unix))]
pub async fn request_recording(_socket: &Path, _req: &RecordRequest) -> Result<RecordReport, String> {
    Err("Recording is only supported on macOS for now".into())
}
