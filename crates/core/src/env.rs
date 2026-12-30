use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
};

use crate::workspace::is_skipped_dir;

pub(crate) const PRIVATE_ENV_FILE: &str = "http-client.private.env.json";

/// Standard JetBrains / REST Client environment map:
/// `{ "dev": { "baseUrl": "http://localhost:3000" }, "prod": { "baseUrl": "https://api.example.com" } }`
pub type EnvFileMap = HashMap<String, HashMap<String, serde_json::Value>>;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LoadedEnvironments {
    pub names: Vec<String>,
    pub merged: EnvFileMap,
}

/// Load `http-client.env.json` and `http-client.private.env.json` from `workspace_root`.
/// Private env values override shared env values for the same environment name.
pub fn load_environments(workspace_root: &Path) -> LoadedEnvironments {
    load_environments_from_dirs(&[workspace_root])
}

/// Environments for one `.http` file, the way JetBrains resolves them: the env files in the
/// workspace root, then those in each folder down to the file's own folder. A nearer file
/// overrides a farther one, and a private file overrides the shared one beside it.
/// A file outside `workspace_root` only sees the root env files.
pub fn load_environments_for_file(workspace_root: &Path, http_file: &Path) -> LoadedEnvironments {
    let mut dirs: Vec<&Path> = vec![workspace_root];
    if http_file.starts_with(workspace_root) {
        let mut nested: Vec<&Path> = http_file
            .ancestors()
            .skip(1)
            .take_while(|dir| *dir != workspace_root)
            .collect();
        nested.reverse();
        dirs.extend(nested);
    }
    load_environments_from_dirs(&dirs)
}

fn load_environments_from_dirs(dirs: &[&Path]) -> LoadedEnvironments {
    let mut merged: EnvFileMap = HashMap::new();

    for dir in dirs {
        for file_name in ["http-client.env.json", PRIVATE_ENV_FILE] {
            let Ok(raw) = fs::read_to_string(dir.join(file_name)) else {
                continue;
            };
            let Ok(parsed) = serde_json::from_str::<EnvFileMap>(&raw) else {
                continue;
            };
            for (env_name, vars) in parsed {
                let entry = merged.entry(env_name).or_default();
                for (k, v) in vars {
                    entry.insert(k, v);
                }
            }
        }
    }

    let mut names: Vec<String> = merged.keys().cloned().collect();
    names.sort();
    LoadedEnvironments { names, merged }
}

/// Every value in the workspace's `http-client.private.env.json` files, whichever folder they
/// are in, so a recording can mask them. Fails if one of the files cannot be read: its values
/// could then not be masked.
pub fn private_values(workspace_root: &Path) -> Result<Vec<String>, String> {
    let mut values = BTreeSet::new();
    collect_private_values(workspace_root, &mut values)?;
    Ok(values.into_iter().collect())
}

fn collect_private_values(dir: &Path, out: &mut BTreeSet<String>) -> Result<(), String> {
    let file = dir.join(PRIVATE_ENV_FILE);
    if file.exists() {
        let parsed = fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|raw| serde_json::from_str(&raw).map_err(|e| e.to_string()))
            .map_err(|e| format!("Cannot read the private values in {}: {e}", file.display()))?;
        collect_leaves(&parsed, out);
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let skipped = is_skipped_dir(&name.to_string_lossy());
        if !skipped && entry.file_type().is_ok_and(|t| t.is_dir()) {
            collect_private_values(&entry.path(), out)?;
        }
    }
    Ok(())
}

fn collect_leaves(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(s) if !s.trim().is_empty() => {
            out.insert(s.clone());
        }
        serde_json::Value::Number(n) => {
            out.insert(n.to_string());
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| collect_leaves(v, out)),
        serde_json::Value::Object(map) => map.values().for_each(|v| collect_leaves(v, out)),
        _ => {}
    }
}

/// Resolve variables for a selected environment + file-level `@var = value` overrides.
pub fn resolve_var_map(
    envs: &LoadedEnvironments,
    active_env: Option<&str>,
    file_vars: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(env_name) = active_env {
        if let Some(vars) = envs.merged.get(env_name) {
            for (k, v) in vars {
                let str_val = match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                out.insert(k.clone(), str_val);
            }
        }
    }
    for (k, v) in file_vars {
        out.insert(k.clone(), v.clone());
    }
    out
}

/// Replace `{{var}}` placeholders and built-in dynamic vars (`{{$timestamp}}`, `{{$guid}}`, `{{$randomInt}}`).
pub fn interpolate(input: &str, vars: &HashMap<String, String>) -> String {
    let mut result = input.to_string();
    for (k, v) in vars {
        let needle = format!("{{{{{k}}}}}");
        if result.contains(&needle) {
            result = result.replace(&needle, v);
        }
    }
    if result.contains("{{$timestamp}}") {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        result = result.replace("{{$timestamp}}", &ts.to_string());
    }
    if result.contains("{{$guid}}") || result.contains("{{$uuid}}") {
        let guid = uuid::Uuid::new_v4().to_string();
        result = result.replace("{{$guid}}", &guid).replace("{{$uuid}}", &guid);
    }
    if result.contains("{{$randomInt}}") {
        let number = uuid::Uuid::new_v4().as_u128() as u32 % 10000;
        result = result.replace("{{$randomInt}}", &number.to_string());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guids_made_at_the_same_time_differ() {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    (0..2000).map(|_| interpolate("{{$uuid}}", &HashMap::new())).collect::<Vec<_>>()
                })
            })
            .collect();
        let all: Vec<String> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
        assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len());
        assert!(all.iter().all(|id| id.len() == 36 && id.as_bytes()[14] == b'4'), "{}", all[0]);
    }

    #[test]
    fn random_ints_are_spread_out() {
        let seen: BTreeSet<String> =
            (0..200).map(|_| interpolate("{{$randomInt}}", &HashMap::new())).collect();
        assert!(seen.len() > 150, "{} different values", seen.len());
        assert!(seen.iter().all(|n| n.parse::<u32>().unwrap() < 10000));
    }

    #[test]
    fn private_env_overrides_shared_and_interpolates() {
        let dir = std::env::temp_dir().join("http_client_core_env_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("http-client.env.json"),
            r#"{"dev":{"baseUrl":"http://localhost:8080","token":"placeholder"}}"#,
        )
        .unwrap();
        fs::write(
            dir.join("http-client.private.env.json"),
            r#"{"dev":{"token":"real-secret"}}"#,
        )
        .unwrap();

        let envs = load_environments(&dir);
        assert_eq!(envs.names, vec!["dev"]);

        let mut file_vars = HashMap::new();
        file_vars.insert("id".into(), "42".into());
        let resolved = resolve_var_map(&envs, Some("dev"), &file_vars);
        let url = interpolate("{{baseUrl}}/users/{{id}}?t={{token}}", &resolved);
        assert_eq!(url, "http://localhost:8080/users/42?t=real-secret");

        let _ = fs::remove_dir_all(&dir);
    }
}
