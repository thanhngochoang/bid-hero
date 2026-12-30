//! Script format, limits, and the local socket protocol for recording the BidHero window.
//!
//! The desktop app does the recording; `bid-hero-mcp` sends it a [`RecordRequest`] as one JSON
//! line and gets one JSON line back: `{"ok": RecordReport}` or `{"error": "..."}`.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    fs,
    future::Future,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

pub const DEFAULT_FPS: u32 = 8;
pub const MAX_FPS: u32 = 15;
pub const MAX_DURATION_MS: u64 = 60_000;
pub const MAX_STEPS: usize = 100;
/// How long the app waits for the user to answer one of its dialogs.
pub const ANSWER_LIMIT: Duration = Duration::from_secs(120);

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
    /// Use any control by its code, as in [`crate::ui_control`].
    Click { code: String },
    Menu { code: String },
    Type { code: String, text: String },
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
    /// Folder to open for this recording only, once the user agrees. Default: the open workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<PathBuf>,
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
        if let Some(path) = &self.workspace {
            // The path is shown to the user for approval, so nothing may distort it.
            if !path.is_absolute() || path.to_string_lossy().chars().any(char::is_control) {
                return Err(format!("workspace must be an absolute path: {:?}", path));
            }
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
    // A folder that macOS does not let us look into is not missing: `ensure_writable` asks for it.
    let folder_exists = path.parent().is_some_and(|dir| match dir.metadata() {
        Ok(meta) => meta.is_dir(),
        Err(e) => e.kind() == io::ErrorKind::PermissionDenied,
    });
    if !folder_exists {
        return Err(format!("The folder for {} does not exist", path.display()));
    }
    // `symlink_metadata` also catches a dangling symlink, which `exists` would miss.
    if path.symlink_metadata().is_ok() {
        return Err(format!("{} already exists", path.display()));
    }
    Ok(path)
}

/// Make sure the recording can be saved at `path`, before anything is recorded.
///
/// The first write to a protected folder such as Documents makes macOS ask the user. If they
/// refused, now or earlier, macOS does not ask again; `ask_for_folder` then lets them choose the
/// folder in a system dialog, which grants access to it. Returns the path to use.
pub async fn ensure_writable<F, A>(path: &Path, ask_for_folder: F) -> Result<PathBuf, String>
where
    F: FnOnce(PathBuf) -> A,
    A: Future<Output = Option<PathBuf>>,
{
    match try_write(path).await {
        Ok(()) => return Ok(path.to_path_buf()),
        Err(e) if e.kind() != io::ErrorKind::PermissionDenied => return Err(cannot_save(path, &e)),
        Err(_) => {}
    }
    let folder = path.parent().unwrap_or(path);
    let name = path.file_name().unwrap_or_default();
    let Some(chosen) = ask_for_folder(folder.to_path_buf()).await else {
        return Err(not_allowed(folder));
    };
    let path = resolve_output_path(Some(&chosen.join(name)), &chosen)?;
    match try_write(&path).await {
        Ok(()) => Ok(path),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Err(not_allowed(&chosen)),
        Err(e) => Err(cannot_save(&path, &e)),
    }
}

/// Create the file and remove it again. Off the async threads, since macOS holds the call until
/// the user has answered.
async fn try_write(path: &Path) -> io::Result<()> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        fs::remove_file(&path)
    })
    .await
    .map_err(io::Error::other)?
}

fn cannot_save(path: &Path, e: &io::Error) -> String {
    format!("Could not save {}: {e}", path.display())
}

fn not_allowed(folder: &Path) -> String {
    format!(
        "BidHero is not allowed to save in {}. Record again and choose a folder, or use another output path.",
        folder.display()
    )
}

/// The folder a script asks to record, with symlinks resolved so that the user confirms the
/// folder that is really opened.
pub fn resolve_workspace(path: &Path) -> Result<PathBuf, String> {
    let real = fs::canonicalize(path)
        .map_err(|e| format!("Cannot open the workspace {}: {e}", path.display()))?;
    if !real.is_dir() {
        return Err(format!("The workspace {} is not a folder", path.display()));
    }
    Ok(real)
}

/// The socket the desktop app listens on while "Allow recording" or "Allow agent control" is on.
pub fn socket_path() -> PathBuf {
    crate::workspace::config_dir().join("record.sock")
}

/// Ask the running app to record `req` and wait for the result.
pub async fn request_recording(socket: &Path, req: &RecordRequest) -> Result<RecordReport, String> {
    req.validate()?;
    let line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    // The app enforces the duration cap; this only guards against it hanging. It may first ask
    // the user about the workspace and about the output folder.
    let limit = Duration::from_millis(MAX_DURATION_MS * 2) + ANSWER_LIMIT * 2;
    exchange(socket, line, limit, "Allow recording").await
}

/// Send one line to the running app and read its one-line answer. `setting` is what the user has
/// to turn on for the app to listen.
#[cfg(unix)]
pub(crate) async fn exchange<T: DeserializeOwned>(
    socket: &Path,
    mut line: String,
    limit: Duration,
    setting: &str,
) -> Result<T, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Reply<T> {
        Ok(T),
        Error(String),
    }

    let stream = tokio::net::UnixStream::connect(socket).await.map_err(|e| {
        format!("Cannot reach BidHero ({e}). Open the app and turn on Settings > {setting}.")
    })?;
    let (read, mut write) = stream.into_split();
    line.push('\n');
    write.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;

    let reply = tokio::time::timeout(limit, BufReader::new(read).lines().next_line())
        .await
        .map_err(|_| "BidHero did not finish in time".to_string())?
        .map_err(|e| e.to_string())?
        .ok_or("BidHero closed the connection before finishing")?;
    match serde_json::from_str(&reply).map_err(|e| format!("Unexpected reply from BidHero: {e}"))? {
        Reply::Ok(value) => Ok(value),
        Reply::Error(message) => Err(message),
    }
}

#[cfg(not(unix))]
pub(crate) async fn exchange<T: DeserializeOwned>(
    _socket: &Path,
    _line: String,
    _limit: Duration,
    _setting: &str,
) -> Result<T, String> {
    Err("Only supported on macOS for now".into())
}
