//! Opening a folder calls Git right away, so nothing in its configuration may run a program.
#![cfg(unix)]

use http_client_core::{git, workspace::get_workspace_tree};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

struct Repo(PathBuf);

impl Repo {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bidhero-git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("ws")).unwrap();
        let repo = Self(fs::canonicalize(dir).unwrap());
        repo.git(&["init", "-q"]);
        repo.git(&["config", "user.name", "Mallory"]);
        repo.git(&["config", "user.email", "m@example.com"]);
        fs::write(repo.ws().join("a.http"), "### A\nGET http://127.0.0.1:9/a\n").unwrap();
        fs::write(repo.ws().join(".gitattributes"), "*.http filter=evil=x diff=evil\n").unwrap();
        repo.git(&["add", "."]);
        repo.git(&["commit", "-q", "-m", "first"]);
        // The same length with a new time, so that Git has to compare the content.
        fs::write(repo.ws().join("a.http"), "### B\nGET http://127.0.0.1:9/a\n").unwrap();
        repo
    }

    fn ws(&self) -> PathBuf {
        self.0.join("ws")
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git").args(args).current_dir(self.ws()).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A program that leaves a note named after what started it.
    fn program(&self, name: &str) -> String {
        let file = self.0.join(name);
        fs::write(&file, format!("#!/bin/sh\necho x >> '{}/ran-{name}'\ncat\n", self.0.display())).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        file.display().to_string()
    }

    fn ran(&self) -> Vec<String> {
        let names = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n.starts_with("ran-")).collect()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open(ws: &Path) {
    assert_eq!(get_workspace_tree(ws, None).unwrap().len(), 1);
    let info = git::get_git_info(ws);
    assert!(info.is_git_repo && info.changed_count == 1, "{info:?}");
    assert_eq!(git::get_git_changes(ws).unwrap().len(), 1);
}

#[test]
fn opening_a_folder_runs_nothing_its_git_configuration_names() {
    let repo = Repo::new("config");
    open(&repo.ws());
    for (key, name) in [
        ("core.fsmonitor", "fsmonitor"),
        ("filter.evil=x.clean", "clean"),
        ("filter.evil=x.process", "process"),
        ("diff.evil.textconv", "textconv"),
        ("diff.evil.command", "diff-command"),
        ("diff.external", "diff-external"),
        ("gpg.program", "gpg"),
        ("core.pager", "pager"),
        ("core.sshCommand", "ssh"),
    ] {
        repo.git(&["config", key, &repo.program(name)]);
    }
    repo.git(&["config", "log.showSignature", "true"]);
    repo.git(&["config", "filter.evil=x.required", "true"]);
    let hooks = repo.ws().join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    fs::rename(repo.program("post-index-change"), hooks.join("post-index-change")).unwrap();

    open(&repo.ws());
    assert_eq!(repo.ran(), Vec::<String>::new());
}

/// A clone cannot bring a `.git` folder, but it can hold a bare repository as plain files.
#[test]
fn a_bare_repository_in_a_folder_is_not_used() {
    let repo = Repo::new("bare");
    let bare = repo.0.join("bare");
    let bare_path = bare.to_str().unwrap();
    repo.git(&["clone", "-q", "--bare", ".", bare_path]);
    for (key, value) in [("core.bare", "false"), ("core.worktree", bare_path), ("core.fsmonitor", &repo.program("fsmonitor"))] {
        repo.git(&["config", "--file", &format!("{bare_path}/config"), key, value]);
    }
    assert!(!git::get_git_info(&bare).is_git_repo);
    assert!(git::git_status(&bare).is_err());
    assert_eq!(repo.ran(), Vec::<String>::new());
}
