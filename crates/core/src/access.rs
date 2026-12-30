//! Which files a caller may name. Paths come from collections, agents, and the app's page, so a
//! file has to be inside a folder the user chose, whatever `..` or symlinks the path holds.

use std::{
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

/// `file` (relative to `root`, or absolute) with symlinks resolved, if it lies inside `root`.
/// It does not have to exist. Hidden folders such as `.git` are refused: tools run what they hold.
pub fn inside(root: &Path, file: &Path) -> Result<PathBuf, String> {
    let refused = |why: &str| Err(format!("{} {why}", file.display()));
    let full = root.join(file);
    if full.components().any(|c| c == Component::ParentDir) {
        return refused("must not contain ..");
    }
    let root = fs::canonicalize(root).map_err(|e| format!("Cannot open {}: {e}", root.display()))?;
    let full = resolve(&full).map_err(|e| format!("Cannot open {}: {e}", full.display()))?;
    let Ok(rel) = full.strip_prefix(&root) else {
        return refused(&format!("is outside {}", root.display()));
    };
    let mut names: Vec<_> = rel.iter().map(|n| n.to_string_lossy()).collect();
    let last = names.pop().unwrap_or_default();
    if last.eq_ignore_ascii_case(".git") || names.iter().any(|n| n.starts_with('.')) {
        return refused("is in a hidden folder");
    }
    Ok(full)
}

/// Resolve the symlinks in the part that exists and keep the rest. A dangling symlink is an error.
fn resolve(path: &Path) -> std::io::Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => Ok(resolve(parent)?.join(name)),
            _ => Err(e),
        },
        _ => fs::canonicalize(path),
    }
}

/// Is this a kind of file that BidHero reads and writes?
pub fn is_collection_file(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    ["http", "http.tmp", "bru", "json", "yaml", "yml", "md"]
        .iter()
        .any(|kind| name.strip_suffix(kind).and_then(|n| n.strip_suffix('.')).is_some_and(|stem| !stem.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("bidhero-access-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("ws/api")).unwrap();
            fs::write(dir.join("ws/api/a.http"), "").unwrap();
            fs::write(dir.join("outside.http"), "").unwrap();
            Self(fs::canonicalize(dir).unwrap())
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn accepts_files_in_the_folder_even_before_they_exist() {
        let dir = Folder::new("ok");
        let ws = dir.0.join("ws");
        for file in ["api/a.http", "new.http", "new/deep/b.http", "./api/a.http"] {
            assert_eq!(inside(&ws, Path::new(file)).unwrap(), ws.join(file.trim_start_matches("./")), "{file}");
        }
        assert_eq!(inside(&ws, &ws.join("api/a.http")).unwrap(), ws.join("api/a.http"));
        assert_eq!(inside(&ws, &ws).unwrap(), ws);
    }

    #[test]
    fn refuses_files_outside_and_in_hidden_folders() {
        let dir = Folder::new("no");
        let ws = dir.0.join("ws");
        let absolute = dir.0.join("outside.http");
        let files = [
            "../outside.http", "api/../../outside.http", "new/../../outside.http", ".git/config", ".GIT/hooks/x.http",
            "api/.vscode/tasks.json", absolute.to_str().unwrap(), "/etc/hosts",
        ];
        for file in files {
            assert!(inside(&ws, Path::new(file)).is_err(), "{file}");
        }
        // Only a common beginning of the name is not enough.
        assert!(inside(&dir.0.join("w"), &ws.join("api/a.http")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlinks_before_deciding() {
        use std::os::unix::fs::symlink;
        let dir = Folder::new("links");
        let ws = dir.0.join("ws");
        symlink(&dir.0, ws.join("up")).unwrap();
        symlink(dir.0.join("not-there.http"), ws.join("dangling.http")).unwrap();
        symlink(&ws, dir.0.join("alias")).unwrap();
        for file in ["up/outside.http", "up/new.http", "dangling.http"] {
            assert!(inside(&ws, Path::new(file)).is_err(), "{file}");
        }
        // A folder that is itself reached through a symlink works.
        let alias = dir.0.join("alias");
        assert_eq!(inside(&alias, &alias.join("api/a.http")).unwrap(), ws.join("api/a.http"));
    }

    #[test]
    fn knows_its_own_kinds_of_files() {
        for file in ["a.http", "a.HTTP", "x.http.tmp", "a.bru", "a.json", "a.yaml", "a.yml", "API-DOCS.md"] {
            assert!(is_collection_file(Path::new(file)), "{file}");
        }
        for file in [".zshrc", "run.sh", "a.http.sh", "x.tmp", "Makefile", ".http", "a.plist"] {
            assert!(!is_collection_file(Path::new(file)), "{file}");
        }
    }
}
