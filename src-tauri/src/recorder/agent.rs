//! One UI action for an AI agent: describe the window, take a picture of it, or use a control.
//! The page decides what an agent may touch; see `src/agent`.

use super::{
    capture::{self, Size},
    clip::Frame,
};
use crate::recording_state::RecordingState;
use base64::{engine::general_purpose::STANDARD, Engine};
use http_client_core::{
    ui_control::{scale_boxes, UiAction, ACTION_TIMEOUT},
    workspace::load_app_settings,
};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const PAGE_TIMEOUT: Duration = Duration::from_secs(5);
/// Twice the page size keeps small text readable; more than this only costs the agent tokens.
const MAX_IMAGE_WIDTH: f64 = 1600.0;

pub async fn act(app: &AppHandle, action: &UiAction) -> Result<Value, String> {
    if !load_app_settings().allow_agent_control {
        return Err("Turn on Settings > Allow agent control in BidHero".into());
    }
    let state = app.state::<RecordingState>();
    let _window = state
        .window
        .try_lock()
        .map_err(|_| "BidHero is busy with a recording or another agent action")?;
    if let UiAction::Snapshot { labels } = action {
        return snapshot(app, &state, *labels).await;
    }
    let _driving = state.begin_agent();
    let message = serde_json::to_value(action).map_err(|e| e.to_string())?;
    state.ask_ui(app, message, ACTION_TIMEOUT).await
}

async fn snapshot(app: &AppHandle, state: &RecordingState, labels: bool) -> Result<Value, String> {
    let window = app
        .get_webview_window("main")
        .ok_or("The BidHero window is not open")?;
    let begin = json!({ "action": "begin_snapshot", "labels": labels });
    let begun = state.ask_ui(app, begin, PAGE_TIMEOUT).await;
    let shot = match &begun {
        Ok(report) => {
            let page_width = report["viewport"]["w"].as_f64().unwrap_or(0.0).max(1.0);
            let width = (page_width * 2.0).min(MAX_IMAGE_WIDTH) as u32;
            capture::snapshot(&window, Size::Width(width)).await.map(|f| (f, page_width))
        }
        Err(e) => Err(e.clone()),
    };
    // Always hand the page back, also when it answered too late.
    let released = state.ask_ui(app, json!({ "action": "end_snapshot" }), PAGE_TIMEOUT).await;
    let (frame, page_width) = shot?;
    released?;

    let mut report = begun?;
    scale_boxes(&mut report, f64::from(frame.width) / page_width);
    report["image"] = json!({ "w": frame.width, "h": frame.height });
    let png = tauri::async_runtime::spawn_blocking(move || to_png(&frame))
        .await
        .map_err(|e| e.to_string())??;
    report["png_base64"] = STANDARD.encode(png).into();
    Ok(report)
}

fn to_png(frame: &Frame) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&frame.rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}
