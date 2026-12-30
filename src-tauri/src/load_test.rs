//! Load tests started in the app: one at a time, never during a recording, and other hosts only
//! after the user agrees in a system dialog, which an agent cannot click.

use crate::{access::Access, recording_state::RecordingState};
use http_client_core::{
    external_import::{parse_collection_for_path, serialize_collection_for_path},
    load::{changed_settings, LoadPlan, LoadTarget, LoadTest},
    recording::ANSWER_LIMIT,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Emitter, State, WebviewWindow};
use tokio::sync::watch;

/// Holds the stop switch of the running test, if there is one.
#[derive(Default)]
pub struct LoadState(Arc<Mutex<Option<watch::Sender<bool>>>>);

/// Held while a test is asked about or runs; dropping it lets the next one start.
#[derive(Debug)]
struct Running(Arc<Mutex<Option<watch::Sender<bool>>>>);

impl Drop for Running {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

impl LoadState {
    fn try_begin(&self) -> Result<(Running, watch::Receiver<bool>), String> {
        let mut slot = self.0.lock().unwrap();
        if slot.is_some() {
            return Err("Another load test has not ended yet. Try again in a few seconds.".into());
        }
        let (stop, stopped) = watch::channel(false);
        *slot = Some(stop);
        Ok((Running(self.0.clone()), stopped))
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn is_running(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    fn stop(&self) {
        if let Some(stop) = &*self.0.lock().unwrap() {
            stop.send_replace(true);
        }
    }
}

#[derive(Deserialize)]
pub struct StartRequest {
    /// Chosen by the page, and sent back with every event of this test.
    run: u64,
    workspace_path: String,
    rel_file: String,
    index: Option<usize>,
    active_env: Option<String>,
    settings: Vec<(String, String)>,
}

/// What the started test will do, with all variables filled in.
#[derive(Serialize)]
pub struct Started {
    ramp_s: u64,
    duration_s: u64,
    max_p95_ms: Option<u64>,
}

/// Returns once the test runs. Its numbers follow as `load-progress` events, and the result or
/// error as `load-finished`.
#[tauri::command]
pub async fn start_load_test(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, LoadState>,
    recording: State<'_, RecordingState>,
    access: State<'_, Access>,
    request: StartRequest,
) -> Result<Started, String> {
    // Taken before looking for a recording, which looks for a load test in the same way.
    let (running, stopped) = state.try_begin()?;
    if recording.is_recording() {
        return Err("Load tests cannot run while recording".into());
    }
    let workspace = access.workspace(&request.workspace_path)?;
    access.file(&workspace.join(&request.rel_file).to_string_lossy())?;
    let target = LoadTarget {
        active_env: request.active_env.as_deref(),
        index: request.index,
        allow_hosts: Vec::new(),
        allow_hint: "BidHero can ask you only about hosts it knows before the test, so put {host} in the URL or in a variable.",
        settings: request.settings,
        uploads: Default::default(),
    };
    let (test, hosts) =
        LoadTest::prepare_to_ask(&workspace, &request.rel_file, target)?;
    if !hosts.is_empty() {
        tokio::time::timeout(ANSWER_LIMIT, confirm(&window, &hosts, &test.plan))
            .await
            .map_err(|_| "Nobody answered the question in BidHero, so the load test did not start")??;
    }
    if *stopped.borrow() {
        return Err("Stopped before the load test began".into());
    }

    let started = Started {
        ramp_s: test.plan.ramp.as_secs(),
        duration_s: test.plan.duration.as_secs(),
        max_p95_ms: test.plan.max_p95_ms,
    };
    let run = request.run;
    tauri::async_runtime::spawn(async move {
        let result = test
            .run(stopped, |progress| {
                let _ = app.emit("load-progress", json!({ "run": run, "progress": progress }));
            })
            .await;
        // Before the event, so the page can start the next test right away.
        drop(running);
        let (report, error) = match result {
            Ok(report) => (Some(report), None),
            Err(e) => (None, Some(e)),
        };
        let _ = app.emit("load-finished", json!({ "run": run, "report": report, "error": error }));
    });
    Ok(started)
}

async fn confirm(window: &WebviewWindow, hosts: &[String], plan: &LoadPlan) -> Result<(), String> {
    const START: &str = "Start Load Test";
    let _ = window.set_focus();
    let choice = rfd::AsyncMessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Load test another server?")
        .set_description(question(hosts, plan))
        .set_buttons(rfd::MessageButtons::OkCancelCustom(START.into(), "Cancel".into()))
        .set_parent(window)
        .show()
        .await;
    if choice == rfd::MessageDialogResult::Custom(START.into()) {
        return Ok(());
    }
    Err("Cancelled. No request was sent.".into())
}

fn question(hosts: &[String], plan: &LoadPlan) -> String {
    let users = if plan.users == 1 { "1 user".into() } else { format!("{} users", plan.users) };
    let ramp = match plan.ramp.as_secs() {
        0 => String::new(),
        seconds => format!(", after a ramp of {seconds} seconds"),
    };
    format!(
        "{users} will send requests as fast as they are answered for {} seconds{ramp}, to:\n\n{}\n\nOnly test servers that you may load.",
        plan.duration.as_secs(),
        hosts.join("\n")
    )
}

#[tauri::command]
pub fn stop_load_test(state: State<'_, LoadState>) {
    state.stop();
}

/// Write settings to the `# @load` lines of a saved file. Returns all of its lines.
#[tauri::command]
pub fn save_load_settings(
    access: State<'_, Access>,
    path: String,
    settings: Vec<(String, String)>,
) -> Result<Vec<(String, String)>, String> {
    if path.to_lowercase().ends_with(".bru") {
        return Err("A .bru file cannot hold load test settings".into());
    }
    let file = access.file(&path)?;
    let raw = fs::read_to_string(&file).map_err(|e| format!("Cannot read {path}: {e}"))?;
    let mut parsed = parse_collection_for_path(Some(&path), &raw);
    parsed.load = changed_settings(&parsed.load, &settings)?;
    fs::write(&file, serialize_collection_for_path(Some(&path), &parsed))
        .map_err(|e| format!("Cannot save {path}: {e}"))?;
    Ok(parsed.load)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_one_test_runs_at_a_time_and_can_be_stopped() {
        let state = LoadState::default();
        state.stop();
        let (first, stopped) = state.try_begin().unwrap();
        assert!(state.is_running() && !*stopped.borrow());
        assert!(state.try_begin().unwrap_err().contains("not ended"));
        state.stop();
        assert!(*stopped.borrow());
        drop(first);
        let (_second, stopped) = state.try_begin().unwrap();
        assert!(!*stopped.borrow());
    }

    #[test]
    fn the_question_names_every_host_and_the_load() {
        let plan = LoadPlan { users: 50, ramp: Duration::from_secs(10), ..LoadPlan::default() };
        let text = question(&["api.example.com".into(), "10.0.0.1".into()], &plan);
        for part in ["50 users", "for 30 seconds", "ramp of 10 seconds", "api.example.com\n10.0.0.1"] {
            assert!(text.contains(part), "{text}");
        }
    }
}
