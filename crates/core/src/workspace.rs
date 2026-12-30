use crate::{
    access::inside,
    external_import::parse_collection_for_path,
    git::get_request_author_meta,
    http_file::{parse_http_file, serialize_http_file},
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionRequestItem {
    pub index: usize,
    pub name: String,
    pub method: String,
    pub url: String,
    pub author: Option<String>,
    pub author_email: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionNode {
    /// Clean display name without `.http` / `.http.tmp`
    pub display_name: String,
    /// Relative path on disk (internal)
    pub file_path: String,
    pub is_draft: bool,
    pub requests: Vec<CollectionRequestItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceEntry {
    pub path: String,
    pub is_draft: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceFormat {
    #[default]
    Http,
    Bru,
    Json,
    Yaml,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedWorkspace {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub local_only: bool,
    #[serde(default)]
    pub format: WorkspaceFormat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub theme: String,
    pub drafts_dir: Option<String>,
    /// Let local tools (`bid-hero-mcp`) record the app window. Off unless the user turns it on.
    #[serde(default)]
    pub allow_recording: bool,
    /// Let a recording send real requests to the hosts its script lists in `live_hosts`.
    #[serde(default)]
    pub allow_live_recording: bool,
    /// Let local tools (`bid-hero-mcp`) see the app window and use its buttons.
    #[serde(default)]
    pub allow_agent_control: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            drafts_dir: None,
            allow_recording: false,
            allow_live_recording: false,
            allow_agent_control: false,
        }
    }
}

pub(crate) fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("bid-hero")
}

/// The app's own folder for requests that belong to no workspace. Created when missing.
pub fn anonymous_workspace() -> io::Result<PathBuf> {
    let dir = config_dir().join("anonymous");
    fs::create_dir_all(&dir)?;
    fs::canonicalize(dir)
}

fn registry_path() -> PathBuf {
    config_dir().join("workspaces.json")
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn load_app_settings() -> AppSettings {
    fs::read_to_string(settings_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_app_settings(settings: &AppSettings) -> io::Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings).unwrap_or_else(|_| "{}".into());
    fs::write(path, json)
}

pub fn load_saved_workspaces() -> Vec<SavedWorkspace> {
    let path = registry_path();
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_workspaces_list(list: &[SavedWorkspace]) -> io::Result<()> {
    let path = registry_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(list).unwrap_or_else(|_| "[]".into());
    fs::write(path, json)
}

pub fn register_workspace(workspace_root: &Path) -> io::Result<Vec<SavedWorkspace>> {
    ensure_draft_gitignored(workspace_root)?;
    let abs = fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let abs_str = abs.to_string_lossy().to_string();
    let name = abs
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| abs_str.clone());

    let mut list = load_saved_workspaces();
    if !list.iter().any(|w| w.path == abs_str) {
        list.push(SavedWorkspace {
            name,
            path: abs_str,
            local_only: false,
            format: WorkspaceFormat::Http,
        });
        save_workspaces_list(&list)?;
    }
    Ok(list)
}

pub fn set_workspace_local_only(path: &str, local_only: bool) -> io::Result<Vec<SavedWorkspace>> {
    let mut list = load_saved_workspaces();
    for w in &mut list {
        if w.path == path {
            w.local_only = local_only;
        }
    }
    save_workspaces_list(&list)?;
    if local_only {
        ensure_local_only_git_exclude(Path::new(path))?;
    }
    Ok(list)
}

pub fn is_workspace_local_only(workspace_root: &Path) -> bool {
    let abs = fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let abs_str = abs.to_string_lossy().to_string();
    load_saved_workspaces()
        .into_iter()
        .find(|w| w.path == abs_str || Path::new(&w.path) == workspace_root)
        .map(|w| w.local_only)
        .unwrap_or(false)
}

pub fn set_workspace_format(path: &str, format: WorkspaceFormat) -> io::Result<Vec<SavedWorkspace>> {
    let mut list = load_saved_workspaces();
    for w in &mut list {
        if w.path == path {
            w.format = format;
        }
    }
    save_workspaces_list(&list)?;
    Ok(list)
}

pub fn get_workspace_format(workspace_root: &Path) -> WorkspaceFormat {
    let abs = fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let abs_str = abs.to_string_lossy().to_string();
    load_saved_workspaces()
        .into_iter()
        .find(|w| w.path == abs_str || Path::new(&w.path) == workspace_root)
        .map(|w| w.format)
        .unwrap_or(WorkspaceFormat::Http)
}

/// Write `*.http`, `*.http.tmp`, `http-client.env.json`, `http-client.private.env.json`
/// into `.git/info/exclude` so Git never tracks them and `.gitignore` stays untouched.
pub fn ensure_local_only_git_exclude(workspace_root: &Path) -> io::Result<()> {
    let git_dir = workspace_root.join(".git");
    if !git_dir.exists() {
        return Ok(());
    }
    let exclude_path = git_dir.join("info").join("exclude");
    if let Some(parent) = exclude_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut content = fs::read_to_string(&exclude_path).unwrap_or_default();
    let mut changed = false;
    for pattern in [
        "*.http",
        "*.http.tmp",
        "http-client.env.json",
        "http-client.private.env.json",
    ] {
        if !content.lines().any(|l| l.trim() == pattern) {
            if !content.is_empty() && !content.ends_with('\n') {
                content.push('\n');
            }
            content.push_str(pattern);
            content.push('\n');
            changed = true;
        }
    }
    if changed {
        fs::write(exclude_path, content)?;
    }
    Ok(())
}

pub fn unregister_workspace(path_to_remove: &str) -> io::Result<Vec<SavedWorkspace>> {
    let mut list = load_saved_workspaces();
    list.retain(|w| w.path != path_to_remove);
    save_workspaces_list(&list)?;
    Ok(list)
}

/// Ensure `*.http.tmp` and `http-client.private.env.json` are listed in `.gitignore`.
pub fn ensure_draft_gitignored(workspace_root: &Path) -> io::Result<()> {
    let gitignore = workspace_root.join(".gitignore");
    let mut content = fs::read_to_string(&gitignore).unwrap_or_default();
    let mut changed = false;

    for pattern in ["*.http.tmp", "http-client.private.env.json"] {
        if !content.lines().any(|l| l.trim() == pattern) {
            if !content.is_empty() && !content.ends_with('\n') {
                content.push('\n');
            }
            content.push_str(pattern);
            content.push('\n');
            changed = true;
        }
    }

    if changed {
        fs::write(gitignore, content)?;
    }
    Ok(())
}

/// List collection files (`.http`, `.json`, `.yaml`/`.yml` depending on workspace format)
/// and `.http.tmp` drafts recursively under `workspace_root`.
pub fn list_workspace_files(workspace_root: &Path) -> io::Result<Vec<WorkspaceEntry>> {
    list_workspace_files_for_format(workspace_root, get_workspace_format(workspace_root))
}

pub fn list_workspace_files_for_format(
    workspace_root: &Path,
    format: WorkspaceFormat,
) -> io::Result<Vec<WorkspaceEntry>> {
    let mut entries = Vec::new();
    collect_files(workspace_root, workspace_root, format, &mut entries).map_err(|e| {
        let folder = workspace_root.display();
        io::Error::new(e.kind(), format!("Cannot read the workspace {folder}: {e}"))
    })?;
    entries.sort_by(|a, b| a.is_draft.cmp(&b.is_draft).then(a.path.cmp(&b.path)));
    Ok(entries)
}

fn is_ignored_json(name_lower: &str) -> bool {
    matches!(
        name_lower,
        "http-client.env.json"
            | "http-client.private.env.json"
            | "package.json"
            | "package-lock.json"
            | "tsconfig.json"
            | "jsconfig.json"
    )
}

fn matches_workspace_format(name_str: &str, format: WorkspaceFormat) -> bool {
    if name_str.ends_with(".http.tmp") {
        return true;
    }
    let lower = name_str.to_lowercase();
    match format {
        WorkspaceFormat::Http => lower.ends_with(".http"),
        WorkspaceFormat::Bru => lower.ends_with(".bru"),
        WorkspaceFormat::Json => lower.ends_with(".json") && !is_ignored_json(&lower),
        WorkspaceFormat::Yaml => lower.ends_with(".yaml") || lower.ends_with(".yml"),
        WorkspaceFormat::Auto => {
            lower.ends_with(".http")
                || lower.ends_with(".bru")
                || (lower.ends_with(".json") && !is_ignored_json(&lower))
                || lower.ends_with(".yaml")
                || lower.ends_with(".yml")
        }
    }
}

/// Folders that never hold collections or environments.
pub(crate) fn is_skipped_dir(name: &str) -> bool {
    name == "node_modules" || name == "target" || name.starts_with('.')
}

/// Fails only if `dir` itself cannot be read; unreadable folders below it are skipped.
fn collect_files(
    root: &Path,
    dir: &Path,
    format: WorkspaceFormat,
    out: &mut Vec<WorkspaceEntry>,
) -> io::Result<()> {
    for item in fs::read_dir(dir)?.flatten() {
        let Ok(ft) = item.file_type() else {
            continue;
        };
        let path = item.path();
        let name = item.file_name();
        let name_str = name.to_string_lossy();

        if ft.is_dir() {
            if is_skipped_dir(&name_str) {
                continue;
            }
            let _ = collect_files(root, &path, format, out);
        } else if ft.is_file() && matches_workspace_format(&name_str, format) {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(WorkspaceEntry {
                path: rel,
                is_draft: name_str.ends_with(".http.tmp"),
            });
        }
    }
    Ok(())
}

/// Save a draft request as `*.http.tmp` inside `custom_drafts_dir` (if configured) or `workspace_root`.
pub fn save_draft(
    workspace_root: &Path,
    custom_drafts_dir: Option<&Path>,
    name: &str,
    content: &str,
) -> io::Result<PathBuf> {
    let base_dir = match custom_drafts_dir {
        Some(dir) => {
            fs::create_dir_all(dir)?;
            dir
        }
        None => {
            if is_workspace_local_only(workspace_root) {
                ensure_local_only_git_exclude(workspace_root)?;
            } else {
                ensure_draft_gitignored(workspace_root)?;
            }
            workspace_root
        }
    };
    let file_name = if name.ends_with(".http.tmp") {
        name.to_string()
    } else {
        format!("{name}.http.tmp")
    };
    // The name can come from an agent, so it must not lead out of the folder.
    inside(base_dir, Path::new(&file_name)).map_err(io::Error::other)?;
    let target = base_dir.join(file_name);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&target, content)?;
    Ok(target)
}

/// Promote a `*.http.tmp` draft into a tracked `*.http` file in the workspace.
pub fn promote_draft(draft_path: &Path, target_http_path: &Path) -> io::Result<()> {
    if let Some(parent) = target_http_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(draft_path, target_http_path)
}

/// Build a Postman/Bruno-style collection tree from `.http` files in `workspace_root`
/// and `.http.tmp` drafts in `custom_drafts_dir` (or `workspace_root` if unset).
pub fn get_workspace_tree(
    workspace_root: &Path,
    custom_drafts_dir: Option<&Path>,
) -> io::Result<Vec<CollectionNode>> {
    let mut entries = list_workspace_files(workspace_root)?;
    if let Some(draft_dir) = custom_drafts_dir {
        entries.retain(|e| !e.is_draft);
        if draft_dir.exists() {
            let mut custom_entries = Vec::new();
            // Collections still load when only the drafts folder cannot be read.
            let _ = collect_files(draft_dir, draft_dir, WorkspaceFormat::Http, &mut custom_entries);
            for mut ce in custom_entries {
                if ce.is_draft {
                    ce.path = draft_dir.join(&ce.path).to_string_lossy().to_string();
                    entries.push(ce);
                }
            }
        }
    }
    let mut nodes = Vec::new();

    for entry in entries {
        let full = if Path::new(&entry.path).is_absolute() {
            PathBuf::from(&entry.path)
        } else {
            workspace_root.join(&entry.path)
        };
        let raw = fs::read_to_string(&full).unwrap_or_default();
        let parsed = parse_collection_for_path(Some(&entry.path), &raw);

        let name_source = Path::new(&entry.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|_| entry.is_draft && Path::new(&entry.path).is_absolute())
            .unwrap_or_else(|| entry.path.clone());

        let display_name = name_source
            .strip_suffix(".http.tmp")
            .or_else(|| name_source.strip_suffix(".http"))
            .or_else(|| name_source.strip_suffix(".bru"))
            .or_else(|| name_source.strip_suffix(".json"))
            .or_else(|| name_source.strip_suffix(".yaml"))
            .or_else(|| name_source.strip_suffix(".yml"))
            .unwrap_or(&name_source)
            .to_string();

        let requests = parsed
            .requests
            .into_iter()
            .map(|r| {
                let meta = if entry.is_draft {
                    None
                } else {
                    get_request_author_meta(workspace_root, &entry.path, r.start_line)
                };
                CollectionRequestItem {
                    index: r.index,
                    name: r.name,
                    method: r.method,
                    url: r.url,
                    author: if entry.is_draft {
                        Some("Local Draft".to_string())
                    } else {
                        meta.as_ref().map(|m| m.name.clone())
                    },
                    author_email: meta.as_ref().map(|m| m.email.clone()),
                    updated_at: meta.map(|m| m.updated_at),
                }
            })
            .collect();

        nodes.push(CollectionNode {
            display_name,
            file_path: entry.path,
            is_draft: entry.is_draft,
            requests,
        });
    }

    Ok(nodes)
}

/// Move a single request from `source_path` (at `request_index`) into `target_path`.
/// If `is_source_draft` is true and the draft becomes empty, the `.http.tmp` file is removed.
pub fn move_request_between_files(
    source_path: &Path,
    request_index: usize,
    target_path: &Path,
    is_source_draft: bool,
) -> io::Result<()> {
    if source_path == target_path {
        return Ok(());
    }

    let src_raw = fs::read_to_string(source_path)?;
    let mut src_doc = parse_http_file(&src_raw);
    if request_index >= src_doc.requests.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Request index out of bounds",
        ));
    }

    let moved_req = src_doc.requests.remove(request_index);

    let tgt_raw = fs::read_to_string(target_path).unwrap_or_default();
    let mut tgt_doc = parse_http_file(&tgt_raw);
    tgt_doc.requests.push(moved_req);

    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(target_path, serialize_http_file(&tgt_doc))?;

    if is_source_draft && src_doc.requests.is_empty() {
        fs::remove_file(source_path)?;
    } else {
        fs::write(source_path, serialize_http_file(&src_doc))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_is_gitignored_and_promotable() {
        let dir = std::env::temp_dir().join("http_client_core_ws_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let draft = save_draft(&dir, None, "scratch", "GET https://example.com\n").unwrap();
        assert!(draft.ends_with("scratch.http.tmp"));

        let gitignore = fs::read_to_string(dir.join(".gitignore")).unwrap();
        assert!(gitignore.lines().any(|l| l == "*.http.tmp"));
        assert!(gitignore.lines().any(|l| l == "http-client.private.env.json"));

        let promoted = dir.join("users/get.http");
        promote_draft(&draft, &promoted).unwrap();
        assert!(!draft.exists());
        assert!(promoted.exists());

        let listed = list_workspace_files(&dir).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].is_draft);
        assert_eq!(listed[0].path, "users/get.http");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn moves_request_from_draft_and_between_collections() {
        let dir = std::env::temp_dir().join("http_client_core_move_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let draft = save_draft(&dir, None, "scratch", "### Ping\nGET https://httpbin.org/get\n").unwrap();
        let col_a = dir.join("users.http");
        let col_b = dir.join("orders.http");
        fs::write(&col_a, "### List Users\nGET https://example.com/users\n").unwrap();
        fs::write(&col_b, "### List Orders\nGET https://example.com/orders\n").unwrap();

        // Move draft into users.http -> draft file should be removed
        move_request_between_files(&draft, 0, &col_a, true).unwrap();
        assert!(!draft.exists());

        // Move request index 1 (Ping) from users.http to orders.http
        move_request_between_files(&col_a, 1, &col_b, false).unwrap();

        let tree = get_workspace_tree(&dir, None).unwrap();
        let users_node = tree.iter().find(|n| n.display_name == "users").unwrap();
        let orders_node = tree.iter().find(|n| n.display_name == "orders").unwrap();
        assert_eq!(users_node.requests.len(), 1);
        assert_eq!(orders_node.requests.len(), 2);
        assert_eq!(orders_node.requests[1].name, "Ping");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_only_excludes_via_git_info_exclude_without_touching_gitignore() {
        let dir = std::env::temp_dir().join("bidhero_local_only_exclude_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".git")).unwrap();

        ensure_local_only_git_exclude(&dir).unwrap();
        assert!(!dir.join(".gitignore").exists());

        let exclude = fs::read_to_string(dir.join(".git/info/exclude")).unwrap();
        assert!(exclude.lines().any(|l| l == "*.http"));
        assert!(exclude.lines().any(|l| l == "*.http.tmp"));
        assert!(exclude.lines().any(|l| l == "http-client.env.json"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_format_reads_json_and_yaml_collections() {
        let dir = std::env::temp_dir().join("bid_hero_ws_format_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("package.json"),
            r#"{"name":"ignored","version":"1.0.0"}"#,
        )
        .unwrap();
        fs::write(
            dir.join("users.json"),
            r#"{"requests":[{"name":"List Users","method":"GET","url":"https://example.com/users"}]}"#,
        )
        .unwrap();
        fs::write(
            dir.join("orders.yaml"),
            "openapi: 3.0.0\npaths:\n  /orders:\n    get:\n      summary: List Orders\n",
        )
        .unwrap();

        let json_only = list_workspace_files_for_format(&dir, WorkspaceFormat::Json).unwrap();
        assert_eq!(json_only.len(), 1);
        assert_eq!(json_only[0].path, "users.json");

        let yaml_only = list_workspace_files_for_format(&dir, WorkspaceFormat::Yaml).unwrap();
        assert_eq!(yaml_only.len(), 1);
        assert_eq!(yaml_only[0].path, "orders.yaml");

        let auto = list_workspace_files_for_format(&dir, WorkspaceFormat::Auto).unwrap();
        assert_eq!(auto.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_workspace_is_an_error_but_an_unreadable_subfolder_is_skipped() {
        use std::os::unix::fs::PermissionsExt;
        let lock = |dir: &Path, mode| fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
        let root = std::env::temp_dir().join(format!("bidhero-denied-{}", std::process::id()));
        let sub = root.join("private");
        fs::create_dir_all(&sub).unwrap();
        fs::write(root.join("users.http"), "GET https://example.com\n").unwrap();

        lock(&sub, 0o000);
        let partial = get_workspace_tree(&root, None);
        lock(&sub, 0o700);
        lock(&root, 0o000);
        let denied = get_workspace_tree(&root, None);
        lock(&root, 0o700);
        fs::remove_dir_all(&root).unwrap();
        let missing = get_workspace_tree(&root, None);

        assert_eq!(partial.unwrap().len(), 1);
        let denied = denied.unwrap_err();
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
        assert!(denied.to_string().contains("bidhero-denied"), "{denied}");
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
