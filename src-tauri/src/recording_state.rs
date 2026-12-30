//! What the rest of the app needs to know about a recording in progress, and the
//! request/reply channel between the recorder and the page.

use http_client_core::runner::RecordingRoute;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

type Reply = Result<Value, String>;

#[derive(Default)]
pub struct RecordingState {
    #[cfg(target_os = "macos")]
    pub listener: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Held by whoever drives the window: a recording, or one agent action at a time.
    #[cfg(target_os = "macos")]
    pub window: tokio::sync::Mutex<()>,
    busy: Arc<AtomicBool>,
    agent: Arc<AtomicBool>,
    route: Mutex<Option<RecordingRoute>>,
    next_id: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
}

/// Held for the length of a recording or an agent action; dropping it ends it.
#[derive(Debug)]
pub struct Busy(Arc<AtomicBool>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl RecordingState {
    pub fn try_begin(&self) -> Result<Busy, String> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err("BidHero is already recording".into());
        }
        Ok(Busy(self.busy.clone()))
    }

    /// Call it while holding `window`, so that one agent action runs at a time.
    pub fn begin_agent(&self) -> Busy {
        self.agent.store(true, Ordering::SeqCst);
        Busy(self.agent.clone())
    }

    /// Is an agent or a recording script using the page right now?
    pub fn is_driven(&self) -> bool {
        self.is_recording() || self.agent.load(Ordering::SeqCst)
    }

    pub fn is_recording(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    pub fn set_route(&self, route: Option<RecordingRoute>) {
        *self.route.lock().unwrap() = route;
    }

    /// Where requests must go right now. An error while a recording is starting or ending,
    /// so nothing slips through to a real server in between.
    pub fn request_route(&self) -> Result<Option<RecordingRoute>, String> {
        match self.route.lock().unwrap().clone() {
            None if self.is_recording() => Err("BidHero is recording. Try again in a moment.".into()),
            route => Ok(route),
        }
    }

    /// Send `message` to the page and wait for its answer.
    pub async fn ask_ui(&self, app: &AppHandle, message: Value, limit: Duration) -> Reply {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id, tx);
        let sent = app
            .emit("recorder-step", serde_json::json!({ "id": id, "step": message }))
            .map_err(|e| e.to_string());
        let reply = match sent {
            Ok(()) => match tokio::time::timeout(limit, rx).await {
                Ok(Ok(reply)) => reply,
                Ok(Err(_)) => Err("The BidHero window closed".into()),
                Err(_) => Err("The BidHero window did not respond in time".into()),
            },
            Err(e) => Err(e),
        };
        self.waiting.lock().unwrap().remove(&id);
        reply
    }

    pub fn answer(&self, id: u64, reply: Reply) {
        if let Some(tx) = self.waiting.lock().unwrap().remove(&id) {
            let _ = tx.send(reply);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_recording_runs_at_a_time() {
        let state = RecordingState::default();
        let first = state.try_begin().unwrap();
        assert!(state.try_begin().unwrap_err().contains("already recording"));
        drop(first);
        assert!(state.try_begin().is_ok());
    }

    #[test]
    fn knows_when_someone_else_drives_the_page() {
        let state = RecordingState::default();
        assert!(!state.is_driven());
        let agent = state.begin_agent();
        assert!(state.is_driven() && !state.is_recording());
        drop(agent);
        assert!(!state.is_driven());
        let _busy = state.try_begin().unwrap();
        assert!(state.is_driven());
    }

    #[test]
    fn requests_are_held_back_until_the_mock_is_up() {
        let state = RecordingState::default();
        assert_eq!(state.request_route().unwrap(), None);
        let _busy = state.try_begin().unwrap();
        assert!(state.request_route().is_err());
        let route = RecordingRoute {
            mock_origin: "http://127.0.0.1:1".into(),
            live_hosts: vec!["api.example.com".into()],
        };
        state.set_route(Some(route.clone()));
        assert_eq!(state.request_route().unwrap(), Some(route));
    }
}
