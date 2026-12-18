use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GitRepoInfo {
    pub is_git_repo: bool,
    pub branch: String,
    pub user_name: String,
    pub user_email: String,
    pub remote_url: String,
    pub ahead: usize,
    pub behind: usize,
    pub changed_count: usize,
}

pub fn parse_ahead_behind(raw: &str) -> (usize, usize) {
    let mut parts = raw.split_whitespace();
    let ahead = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let behind = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (ahead, behind)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestAuthorMeta {
    pub name: String,
    pub email: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitChangedFile {
    pub status: String,
    pub path: String,
    pub last_author: Option<String>,
    pub last_author_email: Option<String>,
    pub updated_at: Option<String>,
}

pub fn get_git_info(repo: &Path) -> GitRepoInfo {
    let is_git = run_git(repo, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false);

    if !is_git {
        return GitRepoInfo::default();
    }

    let (ahead, behind) = run_git(repo, &["rev-list", "--left-right", "--count", "HEAD...@{u}"])
        .map(|s| parse_ahead_behind(&s))
        .unwrap_or((0, 0));

    let changed_count = run_git(repo, &["status", "--porcelain"])
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
        .unwrap_or(0);

    GitRepoInfo {
        is_git_repo: true,
        branch: run_git(repo, &["rev-parse", "--abbrev-ref", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        user_name: run_git(repo, &["config", "user.name"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        user_email: run_git(repo, &["config", "user.email"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        remote_url: run_git(repo, &["config", "--get", "remote.origin.url"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        ahead,
        behind,
        changed_count,
    }
}

/// Resolve the Git author (`name`, `email`, `relative time`) of a specific request block,
/// falling back to the file's last commit author.
pub fn get_request_author_meta(
    repo: &Path,
    rel_file: &str,
    start_line: usize,
) -> Option<RequestAuthorMeta> {
    let line_num = start_line + 1;
    let range_arg = format!("{line_num},{line_num}:{rel_file}");
    if let Ok(out) = run_git(
        repo,
        &["log", "-n", "1", "--format=%an|%ae|%ar", "-L", &range_arg],
    ) {
        if let Some(first_line) = out.lines().next() {
            if let Some(meta) = parse_author_line(first_line) {
                return Some(meta);
            }
        }
    }

    if let Ok(out) = run_git(
        repo,
        &["log", "-n", "1", "--format=%an|%ae|%ar", "--", rel_file],
    ) {
        if let Some(meta) = parse_author_line(&out) {
            return Some(meta);
        }
    }

    None
}

fn parse_author_line(line: &str) -> Option<RequestAuthorMeta> {
    let mut parts = line.trim().splitn(3, '|');
    let name = parts.next()?.trim().to_string();
    let email = parts.next().unwrap_or("").trim().to_string();
    let updated_at = parts.next().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return None;
    }
    Some(RequestAuthorMeta {
        name,
        email,
        updated_at,
    })
}

/// List changed files in the repo with who last committed / is editing them.
pub fn get_git_changes(repo: &Path) -> Result<Vec<GitChangedFile>, String> {
    let status_out = git_status(repo)?;
    let info = get_git_info(repo);
    let mut changes = Vec::new();

    for line in status_out.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = line[..2].trim().to_string();
        let file_path = line[3..].trim().to_string();
        let meta = get_request_author_meta(repo, &file_path, 0);

        changes.push(GitChangedFile {
            status: code,
            path: file_path,
            last_author: meta
                .as_ref()
                .map(|m| m.name.clone())
                .or_else(|| (!info.user_name.is_empty()).then(|| info.user_name.clone())),
            last_author_email: meta
                .as_ref()
                .map(|m| m.email.clone())
                .or_else(|| (!info.user_email.is_empty()).then(|| info.user_email.clone())),
            updated_at: meta
                .map(|m| m.updated_at)
                .or_else(|| Some("uncommitted".to_string())),
        });
    }

    Ok(changes)
}

pub fn git_status(repo: &Path) -> Result<String, String> {
    run_git(repo, &["status", "--porcelain"])
}

pub fn git_pull(repo: &Path) -> Result<String, String> {
    run_git(repo, &["pull"])
}

pub fn git_commit_and_push(repo: &Path, message: &str) -> Result<String, String> {
    run_git(repo, &["add", "."])?;
    run_git(repo, &["commit", "-m", message])?;
    run_git(repo, &["push"])
}

pub fn git_abort_merge(repo: &Path) -> Result<String, String> {
    run_git(repo, &["merge", "--abort"])
}

/// Resolve a conflicted file using `"ours"`, `"theirs"`, or `"both"` (keeps both sides of `.http` markers),
/// then stage the resolved file with `git add`.
pub fn resolve_conflict(repo: &Path, file_path: &str, strategy: &str) -> Result<String, String> {
    match strategy {
        "ours" => {
            run_git(repo, &["checkout", "--ours", "--", file_path])?;
        }
        "theirs" => {
            run_git(repo, &["checkout", "--theirs", "--", file_path])?;
        }
        "both" => {
            let full = repo.join(file_path);
            let raw = std::fs::read_to_string(&full).map_err(|e| e.to_string())?;
            let merged = strip_conflict_markers_keep_both(&raw);
            std::fs::write(&full, merged).map_err(|e| e.to_string())?;
        }
        other => return Err(format!("Unknown conflict strategy: {other}")),
    }
    run_git(repo, &["add", "--", file_path])
}

pub fn strip_conflict_markers_keep_both(content: &str) -> String {
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("<<<<<<<")
            || trimmed.starts_with("=======")
            || trimmed.starts_with(">>>>>>>")
        {
            continue;
        }
        out.push(line);
    }
    let mut joined = out.join("\n");
    if !joined.is_empty() && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_both_requests_when_stripping_conflict_markers() {
        let raw = r#"<<<<<<< HEAD
### Mine
GET https://example.com/a
=======
### Theirs
POST https://example.com/b
>>>>>>> origin/main
"#;
        let merged = strip_conflict_markers_keep_both(raw);
        assert!(!merged.contains("<<<<<<<"));
        assert!(!merged.contains("======="));
        assert!(!merged.contains(">>>>>>>"));
        assert!(merged.contains("### Mine"));
        assert!(merged.contains("### Theirs"));
    }

    #[test]
    fn parses_git_ahead_behind_counts() {
        assert_eq!(parse_ahead_behind("3\t1\n"), (3, 1));
        assert_eq!(parse_ahead_behind("0 0"), (0, 0));
        assert_eq!(parse_ahead_behind(""), (0, 0));
    }
}

fn run_git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).to_string())
    }
}
