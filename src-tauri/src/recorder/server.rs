//! The local socket. It exists only while "Allow recording" or "Allow agent control" is on.

use super::{agent, session};
use crate::recording_state::RecordingState;
use http_client_core::{
    recording::{socket_path, RecordRequest},
    ui_control::UiAction,
    workspace::AppSettings,
};
use serde_json::Value;
use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};
use tauri::{AppHandle, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

const MAX_SCRIPT_BYTES: u64 = 1024 * 1024;

/// Start or stop listening to match the user's settings. Each request checks its own setting again.
pub fn apply_setting(app: &AppHandle, settings: &AppSettings) {
    let enabled = settings.allow_recording || settings.allow_agent_control;
    let state = app.state::<RecordingState>();
    let mut listener = state.listener.lock().unwrap();
    match (enabled, listener.is_some()) {
        (true, false) => {
            let app = app.clone();
            *listener = Some(tauri::async_runtime::spawn(async move {
                if let Err(e) = listen(&app, &socket_path()).await {
                    eprintln!("BidHero recording is unavailable: {e}");
                }
            }));
        }
        (false, true) => {
            if let Some(task) = listener.take() {
                task.abort();
            }
            let _ = fs::remove_file(socket_path());
        }
        _ => {}
    }
}

async fn listen(app: &AppHandle, path: &Path) -> io::Result<()> {
    let listener = bind(path).await?;
    loop {
        let (stream, _) = listener.accept().await?;
        let app = app.clone();
        tauri::async_runtime::spawn(async move { serve(&app, stream).await });
    }
}

async fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if UnixStream::connect(path).await.is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another BidHero window is already listening",
        ));
    }
    // Left behind by a previous run that did not shut down cleanly.
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

async fn serve(app: &AppHandle, stream: UnixStream) {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    let mut reader = BufReader::new(read.take(MAX_SCRIPT_BYTES));
    let result = match reader.read_line(&mut line).await {
        Ok(0) => return,
        Ok(_) => answer(app, &line).await,
        Err(e) => Err(e.to_string()),
    };
    let reply = match result {
        Ok(report) => serde_json::json!({ "ok": report }),
        Err(error) => serde_json::json!({ "error": error }),
    };
    let _ = write.write_all(format!("{reply}\n").as_bytes()).await;
}

async fn answer(app: &AppHandle, line: &str) -> Result<Value, String> {
    if let Some(action) = UiAction::from_line(line)? {
        return agent::act(app, &action).await;
    }
    let report = session::record(app, RecordRequest::from_json(line)?).await?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}
