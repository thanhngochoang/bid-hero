//! One recording: mock server up, steps played in the UI, window captured, file written.

use super::{
    capture::{self, Size},
    clip::{ClipWriter, Frame},
};
use crate::{
    access::Access,
    load_test::LoadState,
    recording_state::{Busy, RecordingState},
};
use http_client_core::{
    mock_server,
    recording::{
        ensure_writable, resolve_output_path, resolve_workspace, RecordReport, RecordRequest, Step,
        StepOutcome, ANSWER_LIMIT, MAX_DURATION_MS,
    },
    runner::RecordingRoute,
    workspace::load_app_settings,
};
use serde_json::{json, Value};
use std::{
    fs,
    future::Future,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, WebviewWindow};
use tokio::sync::{mpsc, watch};

const UI_TIMEOUT: Duration = Duration::from_secs(5);
/// Longer than the 30 s HTTP timeout, so a slow request reports its own error.
const STEP_TIMEOUT: Duration = Duration::from_secs(35);
/// Stillness around the steps, so a viewer can take in each change.
const INTRO: Duration = Duration::from_millis(500);
const AFTER_STEP: Duration = Duration::from_millis(500);
const OUTRO: Duration = Duration::from_millis(1000);
const FRAME_WIDTH: u32 = 1200;
/// Raw frames waiting for the encoder; capture slows down rather than queueing more.
const FRAME_QUEUE: usize = 3;

enum Shot {
    Frame(Frame, i32),
    /// The clip ends here, in milliseconds.
    End(i32),
}

pub async fn record(app: &AppHandle, req: RecordRequest) -> Result<RecordReport, String> {
    let settings = load_app_settings();
    if !settings.allow_recording {
        return Err("Turn on Settings > Allow recording in BidHero".into());
    }
    req.require_live_allowed(settings.allow_live_recording)?;
    let downloads = app.path().download_dir().map_err(|e| e.to_string())?;
    let output = resolve_output_path(req.output_path.as_deref(), &downloads)?;
    let workspace = req.workspace.as_deref().map(resolve_workspace).transpose()?;
    let state = app.state::<RecordingState>();
    let _window = state.window.try_lock().map_err(|_| "BidHero is busy with another recording or agent action")?;
    let _busy: Busy = state.try_begin()?;
    if app.state::<LoadState>().is_running() {
        return Err("A load test is running in BidHero".into());
    }
    let window = app
        .get_webview_window("main")
        .ok_or("The BidHero window is not open")?;

    // Ask for everything first, so that no finished recording is lost to a refusal.
    if let Some(workspace) = &workspace {
        answered(confirm_workspace(&window, workspace)).await??;
    }
    let output = answered(ensure_writable(&output, |folder| choose_folder(&window, folder))).await??;

    let begin = json!({ "action": "begin", "workspace": workspace });
    let access = app.state::<Access>();
    access.set_recording(workspace);
    let begun = state.ask_ui(app, begin, STEP_TIMEOUT).await;
    if begun.is_err() {
        access.set_recording(None);
    }
    let begun = begun?;
    let title = window.title().unwrap_or_else(|_| "BidHero".into());
    let _ = window.set_title(&format!("{title} (Recording)"));

    let result = with_mock(app, &window, &req, &begun, &output).await;

    // Always hand the window back, whatever happened above.
    state.set_route(None);
    let _ = window.set_title(&title);
    let restored = state.ask_ui(app, json!({ "action": "end" }), UI_TIMEOUT).await;
    access.set_recording(None);
    let report = result?;
    restored?;
    Ok(report)
}

async fn answered<T>(question: impl Future<Output = T>) -> Result<T, String> {
    tokio::time::timeout(ANSWER_LIMIT, question)
        .await
        .map_err(|_| "Nobody answered the question in BidHero, so nothing was recorded".into())
}

async fn confirm_workspace(window: &WebviewWindow, workspace: &Path) -> Result<(), String> {
    const OPEN: &str = "Open and Record";
    let _ = window.set_focus();
    let choice = rfd::AsyncMessageDialog::new()
        .set_title("Record another workspace?")
        .set_description(format!(
            "A script wants to open this folder for one recording:\n\n{}\n\nYour current workspace comes back afterwards.",
            workspace.display()
        ))
        .set_buttons(rfd::MessageButtons::OkCancelCustom(OPEN.into(), "Cancel".into()))
        .set_parent(window)
        .show()
        .await;
    if choice == rfd::MessageDialogResult::Custom(OPEN.into()) {
        return Ok(());
    }
    Err(format!("The user did not agree to open {}", workspace.display()))
}

/// macOS lets an app write to a folder the user chose here, even after they refused it before.
async fn choose_folder(window: &WebviewWindow, folder: PathBuf) -> Option<PathBuf> {
    let _ = window.set_focus();
    rfd::AsyncFileDialog::new()
        .set_title(format!(
            "BidHero is not allowed to save recordings in \u{201c}{}\u{201d}. Click Open to allow it, or choose another folder.",
            folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy()
        ))
        .set_directory(&folder)
        .set_parent(window)
        .pick_folder()
        .await
        .map(|chosen| chosen.path().to_path_buf())
}

async fn with_mock(
    app: &AppHandle,
    window: &WebviewWindow,
    req: &RecordRequest,
    begun: &Value,
    output: &Path,
) -> Result<RecordReport, String> {
    let workspace = begun["workspace"]
        .as_str()
        .ok_or("Open a workspace in BidHero before recording")?;
    let mut mock = mock_server::start_mock_server(&PathBuf::from(workspace), 0).await?;
    app.state::<RecordingState>().set_route(Some(RecordingRoute {
        mock_origin: format!("http://127.0.0.1:{}", mock.port),
        live_hosts: req.live_hosts.clone(),
    }));
    let result = film(app, window, req, output).await;
    mock.stop();
    result
}

async fn film(
    app: &AppHandle,
    window: &WebviewWindow,
    req: &RecordRequest,
    output: &Path,
) -> Result<RecordReport, String> {
    let started = Instant::now();
    let (stop_tx, stop_rx) = watch::channel(false);
    let (shot_tx, shot_rx) = mpsc::channel(FRAME_QUEUE);
    let encoder = tauri::async_runtime::spawn_blocking(move || encode(shot_rx));
    let camera = tauri::async_runtime::spawn(capture_loop(
        window.clone(),
        started,
        Duration::from_millis(1000 / u64::from(req.fps())),
        stop_rx,
        shot_tx,
    ));

    let steps = play(app, &req.steps, started).await;
    tokio::time::sleep(OUTRO).await;
    let _ = stop_tx.send(true);
    let captured = camera.await.map_err(|e| e.to_string())?;
    let encoded = encoder.await.map_err(|e| e.to_string())?;
    let duration = captured?;
    let (webp, frames) = encoded?;
    write_new(output, &webp)?;

    Ok(RecordReport {
        output_path: output.to_path_buf(),
        duration_ms: duration,
        size_bytes: webp.len() as u64,
        frames,
        completed: steps.iter().all(|s| s.ok),
        steps,
        live_hosts: req.live_hosts.clone(),
    })
}

/// Run the steps in order, stopping at the first failure or when time is up.
async fn play(app: &AppHandle, steps: &[Step], started: Instant) -> Vec<StepOutcome> {
    let state = app.state::<RecordingState>();
    let cap = Duration::from_millis(MAX_DURATION_MS);
    let mut outcomes = Vec::new();
    tokio::time::sleep(INTRO).await;
    for (index, step) in steps.iter().enumerate() {
        let left = cap.saturating_sub(started.elapsed());
        let run = async {
            // Waits are timed here: WebKit slows page timers down in a covered window.
            if let Step::Wait { ms } = step {
                tokio::time::sleep(Duration::from_millis(*ms)).await;
                return Ok(());
            }
            let message = serde_json::to_value(step).map_err(|e| e.to_string())?;
            state.ask_ui(app, message, STEP_TIMEOUT).await?;
            tokio::time::sleep(AFTER_STEP).await;
            Ok(())
        };
        let error = match tokio::time::timeout(left, run).await {
            Ok(result) => result.err(),
            Err(_) => Some(format!("Stopped at the {} second limit", cap.as_secs())),
        };
        let ok = error.is_none();
        outcomes.push(StepOutcome { index, ok, error });
        if !ok {
            break;
        }
    }
    outcomes
}

async fn capture_loop(
    window: WebviewWindow,
    started: Instant,
    every: Duration,
    stop: watch::Receiver<bool>,
    shots: mpsc::Sender<Shot>,
) -> Result<u64, String> {
    let mut size = Size::Width(FRAME_WIDTH);
    let mut ticks = tokio::time::interval(every);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    while !*stop.borrow() {
        ticks.tick().await;
        let at = started.elapsed().as_millis() as i32;
        let frame = capture::snapshot(&window, size).await?;
        size = Size::Exact(frame.width, frame.height);
        if shots.send(Shot::Frame(frame, at)).await.is_err() {
            break; // The encoder failed and reports why.
        }
    }
    let end = started.elapsed().as_millis();
    let _ = shots.send(Shot::End(end as i32)).await;
    Ok(end as u64)
}

/// Runs on one blocking thread from start to finish: the WebP encoder cannot change threads.
fn encode(mut shots: mpsc::Receiver<Shot>) -> Result<(Vec<u8>, usize), String> {
    let mut clip: Option<ClipWriter> = None;
    while let Some(shot) = shots.blocking_recv() {
        match shot {
            Shot::Frame(frame, at) => {
                if clip.is_none() {
                    clip = Some(ClipWriter::new(frame.width, frame.height)?);
                }
                if let Some(clip) = clip.as_mut() {
                    clip.push(frame, at)?;
                }
            }
            Shot::End(at) => return clip.ok_or("No frames were captured")?.finish(at),
        }
    }
    Err("The recording was interrupted".into())
}

/// `create_new` so a file that appeared during the recording is not overwritten.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(|e| format!("Could not save {}: {e}", path.display()))
}
