//! The local socket. It exists only while "Allow recording" is on.

use super::session;
use crate::recording_state::RecordingState;
use http_client_core::recording::{socket_path, RecordReport, RecordRequest};
use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};
use tauri::{AppHandle, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

const MAX_SCRIPT_BYTES: u64 = 1024 * 1024;

/// Start or stop listening to match the user's setting.
pub fn apply_setting(app: &AppHandle, enabled: bool) {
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
        Ok(_) => record(app, &line).await,
        Err(e) => Err(e.to_string()),
    };
    let reply = match result {
        Ok(report) => serde_json::json!({ "ok": report }),
        Err(error) => serde_json::json!({ "error": error }),
    };
    let _ = write.write_all(format!("{reply}\n").as_bytes()).await;
}

async fn record(app: &AppHandle, line: &str) -> Result<RecordReport, String> {
    session::record(app, RecordRequest::from_json(line)?).await
}
