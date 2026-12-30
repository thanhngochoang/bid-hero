use http_client_core::{
    auth, bid_bundle, collection_runner, curl, env, external_import, git, http_file, mock_server,
    openapi, runner, workspace,
};
use access::Access;
use recording_state::RecordingState;
use std::{fs, path::Path, sync::Mutex};
use tauri::{AppHandle, Manager, State, WebviewWindow};

mod access;
mod load_test;
#[cfg(target_os = "macos")]
mod recorder;
mod recording_state;

struct MockServerState(Mutex<Option<mock_server::MockServerHandle>>);

#[derive(serde::Serialize)]
struct MockStatusDto {
    running: bool,
    port: Option<u16>,
    routes: Vec<mock_server::MockRouteInfo>,
}

#[tauri::command]
fn get_settings() -> workspace::AppSettings {
    workspace::load_app_settings()
}

#[tauri::command]
async fn save_settings(
    #[allow(unused_variables)] app: AppHandle,
    window: WebviewWindow,
    access: State<'_, Access>,
    settings: workspace::AppSettings,
) -> Result<workspace::AppSettings, String> {
    access::confirm_settings(&window, &access, &settings).await?;
    workspace::save_app_settings(&settings).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    recorder::apply_setting(&app, &settings);
    Ok(settings)
}

/// The page's answer to a `recorder-step` event.
#[tauri::command]
fn recorder_reply(
    state: State<'_, RecordingState>,
    id: u64,
    error: Option<String>,
    value: Option<serde_json::Value>,
) {
    state.answer(id, error.map_or(Ok(value.unwrap_or_default()), Err));
}

/// The values the page must mask while it is being recorded.
#[tauri::command]
fn get_private_values(access: State<'_, Access>, workspace_path: String) -> Result<Vec<String>, String> {
    env::private_values(&access.workspace(&workspace_path)?)
}

fn refuse_while_recording(state: &RecordingState) -> Result<(), String> {
    if state.is_recording() {
        return Err("Fetching a token is blocked while recording".into());
    }
    Ok(())
}

#[tauri::command]
fn get_workspaces() -> Vec<workspace::SavedWorkspace> {
    workspace::load_saved_workspaces()
}

#[tauri::command]
fn get_anonymous_workspace() -> Result<String, String> {
    let dir = workspace::anonymous_workspace().map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().to_string())
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .pick_folder()
        .await
        .map(|h| app.state::<Access>().pick(h.path()))
}

#[tauri::command]
async fn pick_file(app: AppHandle) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .pick_file()
        .await
        .map(|h| app.state::<Access>().pick(h.path()))
}

#[tauri::command]
fn add_workspace(access: State<'_, Access>, path: String) -> Result<Vec<workspace::SavedWorkspace>, String> {
    workspace::register_workspace(&access.picked(&path)?).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_workspace_local_only(
    access: State<'_, Access>,
    path: String,
    local_only: bool,
) -> Result<Vec<workspace::SavedWorkspace>, String> {
    access.workspace(&path)?;
    workspace::set_workspace_local_only(&path, local_only).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_workspace_format(
    path: String,
    format: workspace::WorkspaceFormat,
) -> Result<Vec<workspace::SavedWorkspace>, String> {
    workspace::set_workspace_format(&path, format).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_workspace(path: String) -> Result<Vec<workspace::SavedWorkspace>, String> {
    workspace::unregister_workspace(&path).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_workspace_tree(
    recording: State<'_, RecordingState>,
    access: State<'_, Access>,
    path: String,
) -> Result<Vec<workspace::CollectionNode>, String> {
    let root = access.workspace(&path)?;
    let settings = workspace::load_app_settings();
    let custom_drafts = settings
        .drafts_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(Path::new);
    let tree = workspace::get_workspace_tree(&root, custom_drafts).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            // Choosing a folder in the system dialog also grants access to it.
            return format!("{e}. Add the folder again with + to allow it.");
        }
        e.to_string()
    })?;
    // A recording leaves no trace, and its folder may not even be on the list.
    if !recording.is_recording() {
        if workspace::is_workspace_local_only(&root) {
            workspace::ensure_local_only_git_exclude(&root).map_err(|e| e.to_string())?;
        } else {
            workspace::ensure_draft_gitignored(&root).map_err(|e| e.to_string())?;
        }
    }
    Ok(tree)
}

#[tauri::command]
fn move_request(
    access: State<'_, Access>,
    workspace_path: String,
    source_file: String,
    request_index: usize,
    target_file: String,
    is_source_draft: bool,
) -> Result<(), String> {
    let root = access.workspace(&workspace_path)?;
    // `join` keeps an absolute path, such as a draft in its own folder.
    let src_path = access.file(&root.join(source_file).to_string_lossy())?;
    let tgt_path = access.file(&root.join(target_file).to_string_lossy())?;
    workspace::move_request_between_files(&src_path, request_index, &tgt_path, is_source_draft)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_environments(
    access: State<'_, Access>,
    workspace_path: String,
    file_path: Option<String>,
) -> Result<env::LoadedEnvironments, String> {
    let root = access.workspace(&workspace_path)?;
    Ok(match file_path {
        Some(file) => env::load_environments_for_file(&root, Path::new(&file)),
        None => env::load_environments(&root),
    })
}

#[tauri::command]
fn read_env_file(access: State<'_, Access>, workspace_path: String, private: bool) -> Result<String, String> {
    let name = if private {
        "http-client.private.env.json"
    } else {
        "http-client.env.json"
    };
    Ok(fs::read_to_string(access.workspace(&workspace_path)?.join(name)).unwrap_or_else(|_| {
        "{\n  \"dev\": {\n    \"baseUrl\": \"http://localhost:3000\"\n  }\n}\n".to_string()
    }))
}

#[tauri::command]
fn save_env_file(access: State<'_, Access>, workspace_path: String, private: bool, content: String) -> Result<(), String> {
    let root = access.workspace(&workspace_path)?;
    if workspace::is_workspace_local_only(&root) {
        workspace::ensure_local_only_git_exclude(&root).map_err(|e| e.to_string())?;
    } else {
        workspace::ensure_draft_gitignored(&root).map_err(|e| e.to_string())?;
    }
    let name = if private {
        "http-client.private.env.json"
    } else {
        "http-client.env.json"
    };
    fs::write(root.join(name), content).map_err(|e| e.to_string())
}

#[tauri::command]
fn convert_curl(curl_cmd: String) -> Result<String, String> {
    curl::curl_to_http(&curl_cmd).map_err(|e| e.to_string())
}

#[tauri::command]
fn parse_http_content(content: String, file_path: Option<String>) -> http_file::ParsedHttpFile {
    external_import::parse_collection_for_path(file_path.as_deref(), &content)
}

#[tauri::command]
fn serialize_http_content(parsed: http_file::ParsedHttpFile, file_path: Option<String>) -> String {
    external_import::serialize_collection_for_path(file_path.as_deref(), &parsed)
}

#[tauri::command]
async fn execute_http_request(
    recording: State<'_, RecordingState>,
    access: State<'_, Access>,
    workspace_path: Option<String>,
    file_path: Option<String>,
    active_env: Option<String>,
    content: String,
    request_index: usize,
    globals: Option<std::collections::HashMap<String, String>>,
) -> Result<runner::ExecutionResult, String> {
    let parsed = external_import::parse_collection_for_path(file_path.as_deref(), &content);
    let req = parsed
        .requests
        .get(request_index)
        .ok_or_else(|| "Không tìm thấy request để chạy".to_string())?;
    let ws_root = workspace_path.map(|path| access.workspace(&path)).transpose()?;
    let file = file_path.map(|path| access.file(&path)).transpose()?;
    let globals = globals.unwrap_or_default();
    let ctx = runner::RequestContext {
        workspace_root: ws_root.as_deref(),
        file_path: file.as_deref(),
        active_env: active_env.as_deref(),
        globals: &globals,
        uploads: &runner::Uploads::Anywhere,
    };
    let (vars, auth) = (&parsed.file_vars, &parsed.collection_auth);
    match recording.request_route()? {
        Some(route) => runner::execute_request_recorded(&ctx, vars, auth, req, &route).await,
        None => runner::execute_request_in(&ctx, vars, auth, req).await,
    }
}

#[tauri::command]
fn read_http_file(access: State<'_, Access>, path: String) -> Result<String, String> {
    // A spec to import can be anywhere, if the user picked it.
    let file = access.picked(&path).or_else(|_| access.file(&path))?;
    fs::read_to_string(file).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_http_file(access: State<'_, Access>, path: String, content: String) -> Result<(), String> {
    let target = access.file(&path)?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(target, content).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_http_file(access: State<'_, Access>, path: String) -> Result<(), String> {
    fs::remove_file(access.file(&path)?).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_draft(access: State<'_, Access>, workspace_path: String, name: String, content: String) -> Result<String, String> {
    let settings = workspace::load_app_settings();
    let custom_drafts = settings
        .drafts_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(Path::new);
    let saved = workspace::save_draft(
        &access.workspace(&workspace_path)?,
        custom_drafts,
        &name,
        &content,
    )
    .map_err(|e| e.to_string())?;
    Ok(saved.to_string_lossy().to_string())
}

#[tauri::command]
fn get_git_info(access: State<'_, Access>, repo_path: String) -> Result<git::GitRepoInfo, String> {
    Ok(git::get_git_info(&access.workspace(&repo_path)?))
}

#[tauri::command]
fn get_git_changes(access: State<'_, Access>, repo_path: String) -> Result<Vec<git::GitChangedFile>, String> {
    git::get_git_changes(&access.workspace(&repo_path)?)
}

#[tauri::command]
fn git_pull(access: State<'_, Access>, repo_path: String) -> Result<String, String> {
    git::git_pull(&access.workspace(&repo_path)?)
}

#[tauri::command]
fn git_commit_push(access: State<'_, Access>, repo_path: String, message: String) -> Result<String, String> {
    git::git_commit_and_push(&access.workspace(&repo_path)?, &message)
}

#[tauri::command]
fn resolve_git_conflict(
    access: State<'_, Access>,
    repo_path: String,
    file_path: String,
    strategy: String,
) -> Result<String, String> {
    git::resolve_conflict(&access.workspace(&repo_path)?, &file_path, &strategy)
}

#[tauri::command]
async fn pick_save_file(app: AppHandle, default_name: String) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_file_name(default_name)
        .save_file()
        .await
        .map(|h| app.state::<Access>().pick(h.path()))
}

#[tauri::command]
fn export_bid_bundle(
    access: State<'_, Access>,
    workspace_path: String,
    rel_files: Vec<String>,
    output_path: String,
) -> Result<usize, String> {
    // The page adds the ending when the user leaves it out.
    let output = match output_path.strip_suffix(".bid") {
        Some(name) => access.picked(&output_path).or_else(|_| access.picked(name).map(|_| (&output_path).into()))?,
        None => return Err("The file must end with .bid".into()),
    };
    let root = access.workspace(&workspace_path)?;
    for file in &rel_files {
        access.file(&root.join(file).to_string_lossy())?;
    }
    bid_bundle::export_bid_file(
        &root,
        &rel_files,
        &output,
    )
}

#[tauri::command]
fn import_bid_bundle(access: State<'_, Access>, workspace_path: String, bid_path: String) -> Result<Vec<String>, String> {
    bid_bundle::import_bid_file(&access.workspace(&workspace_path)?, &access.picked(&bid_path)?)
}

#[tauri::command]
fn import_external_file(access: State<'_, Access>, workspace_path: String, raw_content: String) -> Result<Vec<String>, String> {
    external_import::import_external_json_or_yaml(&access.workspace(&workspace_path)?, &raw_content)
}

#[tauri::command]
fn generate_docs(access: State<'_, Access>, workspace_path: String) -> Result<String, String> {
    openapi::generate_markdown_docs(&access.workspace(&workspace_path)?)
}

#[tauri::command]
async fn oauth2_fetch_token(
    recording: State<'_, RecordingState>,
    token_url: String,
    client_id: String,
    client_secret: String,
    scope: Option<String>,
) -> Result<String, String> {
    refuse_while_recording(&recording)?;
    auth::fetch_oauth2_client_credentials(&token_url, &client_id, &client_secret, scope.as_deref())
        .await
}

/// Open a checked web address. Never through a shell, which would run what follows a `&`.
fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let (program, args) = ("open", [url]);
    #[cfg(target_os = "windows")]
    let (program, args) = ("rundll32", ["url.dll,FileProtocolHandler", url]);
    #[cfg(target_os = "linux")]
    let (program, args) = ("xdg-open", [url]);
    std::process::Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot open the browser: {e}"))
}

#[tauri::command]
async fn oauth2_pkce_authorize(
    recording: State<'_, RecordingState>,
    auth_url: String,
    token_url: String,
    client_id: String,
    scope: Option<String>,
) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    refuse_while_recording(&recording)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Failed to bind local OAuth callback: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let (verifier, challenge) = auth::generate_pkce_pair();
    let login = auth::pkce_authorization_url(&auth_url, &client_id, &redirect_uri, &challenge, scope.as_deref())?;
    open_browser(login.as_str())?;

    let (mut socket, _) = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        listener.accept(),
    )
    .await
    .map_err(|_| "OAuth2 login timed out (120s)".to_string())?
    .map_err(|e| e.to_string())?;

    let mut buf = [0u8; 4096];
    let n = socket.read(&mut buf).await.map_err(|e| e.to_string())?;
    let req_str = String::from_utf8_lossy(&buf[..n]);
    let first_line = req_str.lines().next().unwrap_or("");
    let path_part = first_line.split_whitespace().nth(1).unwrap_or("");
    let parsed_cb = reqwest::Url::parse(&format!("http://127.0.0.1{path_part}"))
        .map_err(|e| format!("Invalid OAuth callback URL: {e}"))?;
    let code = parsed_cb
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.to_string())
        .ok_or("Missing `code` in OAuth2 callback")?;

    let html_resp = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html><body><h3>BidHero: Authorization complete! You can close this tab.</h3></body></html>";
    let _ = socket.write_all(html_resp.as_bytes()).await;

    let client = reqwest::Client::new();
    let resp = client
        .post(&token_url)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("code", &code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", &verifier),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    json.get("access_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("Missing `access_token` in PKCE response: {json}"))
}

#[tauri::command]
fn git_abort_merge(access: State<'_, Access>, repo_path: String) -> Result<String, String> {
    git::git_abort_merge(&access.workspace(&repo_path)?)
}

#[tauri::command]
async fn run_collection(
    recording: State<'_, RecordingState>,
    access: State<'_, Access>,
    workspace_path: String,
    rel_file: String,
    active_env: Option<String>,
) -> Result<collection_runner::CollectionRunReport, String> {
    let (root, env) = (access.workspace(&workspace_path)?, active_env.as_deref());
    access.file(&root.join(&rel_file).to_string_lossy())?;
    match recording.request_route()? {
        Some(route) => {
            collection_runner::run_collection_file_recorded(&root, &rel_file, env, &route).await
        }
        None => collection_runner::run_collection_file(&root, &rel_file, env).await,
    }
}

#[tauri::command]
async fn start_mock(
    access: State<'_, Access>,
    state: State<'_, MockServerState>,
    workspace_path: String,
    port: u16,
) -> Result<MockStatusDto, String> {
    {
        let mut guard = state.0.lock().map_err(|e| e.to_string())?;
        if let Some(mut existing) = guard.take() {
            existing.stop();
        }
    }
    let handle = mock_server::start_mock_server(&access.workspace(&workspace_path)?, port).await?;
    let dto = MockStatusDto {
        running: true,
        port: Some(handle.port),
        routes: handle.routes.clone(),
    };
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    *guard = Some(handle);
    Ok(dto)
}

#[tauri::command]
fn stop_mock(state: State<'_, MockServerState>) -> Result<MockStatusDto, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    if let Some(mut existing) = guard.take() {
        existing.stop();
    }
    Ok(MockStatusDto {
        running: false,
        port: None,
        routes: vec![],
    })
}

#[tauri::command]
fn get_mock_status(state: State<'_, MockServerState>) -> Result<MockStatusDto, String> {
    let guard = state.0.lock().map_err(|e| e.to_string())?;
    match &*guard {
        Some(h) => Ok(MockStatusDto {
            running: true,
            port: Some(h.port),
            routes: h.routes.clone(),
        }),
        None => Ok(MockStatusDto {
            running: false,
            port: None,
            routes: vec![],
        }),
    }
}

#[cfg(target_os = "macos")]
fn set_macos_app_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let icon_bytes: &[u8] = include_bytes!("../icons/icon.png");
    let data = NSData::with_bytes(icon_bytes);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(mtm);
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(MockServerState(Mutex::new(None)))
        .manage(RecordingState::default())
        .manage(Access::default())
        .manage(load_test::LoadState::default())
        .setup(|_app| {
            #[cfg(target_os = "macos")]
            {
                set_macos_app_icon();
                recorder::apply_setting(_app.handle(), &workspace::load_app_settings());
            }
            Ok(())
        })
        .invoke_handler(access::guarded(tauri::generate_handler![
            get_settings,
            save_settings,
            recorder_reply,
            get_private_values,
            get_workspaces,
            get_anonymous_workspace,
            pick_folder,
            pick_file,
            pick_save_file,
            export_bid_bundle,
            import_bid_bundle,
            import_external_file,
            generate_docs,
            oauth2_fetch_token,
            oauth2_pkce_authorize,
            run_collection,
            load_test::start_load_test,
            load_test::stop_load_test,
            load_test::save_load_settings,
            start_mock,
            stop_mock,
            get_mock_status,
            add_workspace,
            set_workspace_local_only,
            set_workspace_format,
            remove_workspace,
            get_workspace_tree,
            move_request,
            get_environments,
            read_env_file,
            save_env_file,
            convert_curl,
            parse_http_content,
            serialize_http_content,
            execute_http_request,
            read_http_file,
            save_http_file,
            delete_http_file,
            save_draft,
            get_git_info,
            get_git_changes,
            git_pull,
            git_commit_push,
            resolve_git_conflict,
            git_abort_merge,
        ]))
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
