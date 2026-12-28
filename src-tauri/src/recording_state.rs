//! What the rest of the app needs to know about a recording in progress, and the
//! request/reply channel between the recorder and the page.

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
    busy: Arc<AtomicBool>,
    mock_origin: Mutex<Option<String>>,
    next_id: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
}

/// Held for the length of a recording; dropping it lets the next one start.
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

    pub fn is_recording(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    pub fn set_mock_origin(&self, origin: Option<String>) {
        *self.mock_origin.lock().unwrap() = origin;
    }

    /// Where requests must go right now. An error while a recording is starting or ending,
    /// so nothing slips through to a real server in between.
    pub fn request_target(&self) -> Result<Option<String>, String> {
        match self.mock_origin.lock().unwrap().clone() {
            None if self.is_recording() => Err("BidHero is recording. Try again in a moment.".into()),
            origin => Ok(origin),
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
    fn requests_are_held_back_until_the_mock_is_up() {
        let state = RecordingState::default();
        assert_eq!(state.request_target().unwrap(), None);
        let _busy = state.try_begin().unwrap();
        assert!(state.request_target().is_err());
        state.set_mock_origin(Some("http://127.0.0.1:1".into()));
        assert_eq!(state.request_target().unwrap().as_deref(), Some("http://127.0.0.1:1"));
    }
}
