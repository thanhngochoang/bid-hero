//! What the page may ask for. The page shows text from collections, servers, and Git, and an agent
//! can drive it, so the limits are checked here and not only in the page.

use crate::recording_state::RecordingState;
use http_client_core::{
    access::{inside, is_collection_file},
    workspace::{self, AppSettings},
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{ipc::Invoke, Manager, WebviewWindow};

/// Commands left to the user while an agent or a recording script drives the page.
/// `src/agent/policy.ts` has the same list and explains the refusal earlier.
const USER_ONLY: [&str; 13] = [
    "delete_http_file",
    "remove_workspace",
    "set_workspace_local_only",
    "set_workspace_format",
    "save_settings",
    "git_pull",
    "git_commit_push",
    "git_abort_merge",
    "resolve_git_conflict",
    "oauth2_pkce_authorize",
    "pick_folder",
    "pick_file",
    "pick_save_file",
];

fn refusal(command: &str, driven: bool) -> Option<String> {
    (driven && USER_ONLY.contains(&command)).then(|| format!("{command} is left to the user"))
}

/// Check every call from the page before the command runs.
pub fn guarded(commands: impl Fn(Invoke) -> bool + Send + Sync + 'static) -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
    move |invoke| {
        let driven = invoke.message.webview_ref().state::<RecordingState>().is_driven();
        match refusal(invoke.message.command(), driven) {
            Some(why) => {
                invoke.resolver.reject(why);
                true
            }
            None => commands(invoke),
        }
    }
}

/// The folders and files the user chose: saved workspaces, the drafts folder, and what they
/// picked in a system dialog since the app started.
#[derive(Default)]
pub struct Access {
    picked: Mutex<HashSet<String>>,
    /// Opened for one recording, after the user agreed.
    recording: Mutex<Option<PathBuf>>,
}

impl Access {
    /// Remember what a system dialog returned.
    pub fn pick(&self, path: &Path) -> String {
        let path = path.to_string_lossy().to_string();
        self.picked.lock().unwrap().insert(path.clone());
        path
    }

    /// Fails unless the user picked this path in a system dialog.
    pub fn picked(&self, path: &str) -> Result<PathBuf, String> {
        if self.picked.lock().unwrap().contains(path) {
            return Ok(path.into());
        }
        Err(format!("{path} was not chosen in a file dialog"))
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn set_recording(&self, folder: Option<PathBuf>) {
        *self.recording.lock().unwrap() = folder;
    }

    fn workspaces(&self) -> Vec<PathBuf> {
        let saved = workspace::load_saved_workspaces().into_iter().map(|w| w.path.into());
        let recording = self.recording.lock().unwrap().clone();
        saved.chain(workspace::anonymous_workspace().ok()).chain(recording).collect()
    }

    /// A folder on the user's list.
    pub fn workspace(&self, path: &str) -> Result<PathBuf, String> {
        known_folder(&self.workspaces(), Path::new(path))
    }

    /// A collection or draft, which does not have to exist yet.
    pub fn file(&self, path: &str) -> Result<PathBuf, String> {
        let drafts = workspace::load_app_settings().drafts_dir.filter(|d| !d.trim().is_empty());
        let roots: Vec<PathBuf> = self.workspaces().into_iter().chain(drafts.map(PathBuf::from)).collect();
        known_file(&roots, Path::new(path))
    }
}

fn known_folder(known: &[PathBuf], folder: &Path) -> Result<PathBuf, String> {
    let real = fs::canonicalize(folder).ok();
    // The plain comparison keeps the real error of a folder that is gone or cannot be read.
    if known.iter().any(|k| k == folder || (real.is_some() && fs::canonicalize(k).ok() == real)) {
        return Ok(folder.into());
    }
    Err(format!("{} is not one of your workspaces", folder.display()))
}

fn known_file(roots: &[PathBuf], file: &Path) -> Result<PathBuf, String> {
    if !file.is_absolute() {
        return Err(format!("{} is not a full path", file.display()));
    }
    let Some(found) = roots.iter().find_map(|root| inside(root, file).ok()) else {
        return Err(format!("{} is not in one of your workspaces", file.display()));
    };
    if !is_collection_file(&found) {
        return Err(format!("{} is not a collection file", file.display()));
    }
    Ok(found)
}

/// What new settings would open up, in words for the user.
fn openings(old: &AppSettings, new: &AppSettings, picked: impl Fn(&str) -> bool) -> Vec<String> {
    let mut list = Vec::new();
    for (was, is, text) in [
        (old.allow_recording, new.allow_recording, "Programs on this computer can record this window."),
        (old.allow_live_recording, new.allow_live_recording, "Recordings can send real requests."),
        (old.allow_agent_control, new.allow_agent_control, "Programs on this computer can see this window and use its buttons."),
    ] {
        if is && !was {
            list.push(text.to_string());
        }
    }
    if let Some(dir) = new.drafts_dir.as_deref().filter(|d| !d.trim().is_empty()) {
        if old.drafts_dir.as_deref() != Some(dir) && !picked(dir) {
            list.push(format!("BidHero reads and writes drafts in {dir}"));
        }
    }
    list
}

/// Ask in a system dialog, which neither an agent nor text on the page can click.
pub async fn confirm_settings(window: &WebviewWindow, access: &Access, new: &AppSettings) -> Result<(), String> {
    const ALLOW: &str = "Allow";
    let list = openings(&workspace::load_app_settings(), new, |dir| access.picked(dir).is_ok());
    if list.is_empty() {
        return Ok(());
    }
    let choice = rfd::AsyncMessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Allow this?")
        .set_description(list.join("\n\n"))
        .set_buttons(rfd::MessageButtons::OkCancelCustom(ALLOW.into(), "Cancel".into()))
        .set_parent(window)
        .show()
        .await;
    if choice == rfd::MessageDialogResult::Custom(ALLOW.into()) {
        return Ok(());
    }
    Err("Settings were not saved".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_only_commands_are_refused_only_while_the_page_is_driven() {
        assert!(refusal("delete_http_file", true).is_some());
        assert_eq!(refusal("delete_http_file", false), None);
        assert_eq!(refusal("read_http_file", true), None);
    }

    #[test]
    fn the_page_has_the_same_list() {
        let policy = include_str!("../../src/agent/policy.ts");
        let list = policy.split("const USER_ONLY_CALLS = new Set([").nth(1).unwrap().split(']').next().unwrap();
        let page: Vec<&str> = list.split(',').map(|s| s.trim().trim_matches('"')).filter(|s| !s.is_empty()).collect();
        assert_eq!(page, USER_ONLY);
        let commands = include_str!("lib.rs");
        for command in USER_ONLY {
            assert!(commands.contains(&format!("fn {command}(")), "{command}");
        }
    }

    #[test]
    fn only_collection_files_in_known_folders_can_be_named() {
        let dir = std::env::temp_dir().join(format!("bidhero-app-access-{}", std::process::id()));
        fs::create_dir_all(dir.join("ws")).unwrap();
        let dir = fs::canonicalize(&dir).unwrap();
        let roots = [dir.join("ws")];
        let ok = known_file(&roots, &dir.join("ws/new/a.http"));
        let refused = ["other.http", "ws/run.sh", "ws/.git/config", "ws/../other.http"].map(|f| known_file(&roots, &dir.join(f)));
        let relative = known_file(&roots, Path::new("a.http"));
        let folders = [known_folder(&roots, &dir.join("ws/.")), known_folder(&roots, &dir)];
        let gone = known_folder(&[dir.join("gone")], &dir.join("gone"));
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(ok.unwrap(), dir.join("ws/new/a.http"));
        assert!(refused.iter().all(|r| r.is_err()) && relative.is_err(), "{refused:?}");
        assert!(folders[0].is_ok() && folders[1].is_err(), "{folders:?}");
        assert!(gone.is_ok());
    }

    #[test]
    fn asks_only_about_what_is_newly_allowed() {
        let ask = |old: &AppSettings, new: &AppSettings| openings(old, new, |dir| dir == "/picked").len();
        let off = AppSettings::default();
        let on = AppSettings { allow_recording: true, allow_agent_control: true, ..off.clone() };
        let drafts = |dir: &str| AppSettings { drafts_dir: Some(dir.into()), ..off.clone() };
        assert_eq!((ask(&off, &on), ask(&on, &on), ask(&on, &off)), (2, 0, 0));
        assert_eq!((ask(&off, &drafts("/typed")), ask(&off, &drafts("/picked"))), (1, 0));
        assert_eq!((ask(&drafts("/typed"), &drafts("/typed")), ask(&drafts("/a"), &off)), (0, 0));
    }
}
