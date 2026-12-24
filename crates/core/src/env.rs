use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::Path};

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
        for file_name in ["http-client.env.json", "http-client.private.env.json"] {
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
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let guid = format!(
            "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
            (nanos & 0xffff_ffff) as u32,
            ((nanos >> 32) & 0xffff) as u16,
            ((nanos >> 48) & 0x0fff) as u16,
            ((nanos >> 60) & 0x0fff) as u16,
            (nanos ^ 0x5a5a_a5a5_1234) & 0xffff_ffff_ffff
        );
        result = result.replace("{{$guid}}", &guid).replace("{{$uuid}}", &guid);
    }
    if result.contains("{{$randomInt}}") {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| (d.subsec_nanos() % 10000) as u32)
            .unwrap_or(42);
        result = result.replace("{{$randomInt}}", &nanos.to_string());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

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
