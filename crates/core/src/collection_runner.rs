use crate::{
    http_file::parse_http_file,
    runner::{execute_request_in, execute_request_recorded, RecordingRoute, RequestContext, Uploads},
    tests_engine::AssertionOutcome,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::Path, time::Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionStepResult {
    pub index: usize,
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub elapsed_ms: u128,
    pub passed: bool,
    pub error: Option<String>,
    pub assertions: Vec<AssertionOutcome>,
    pub extracted_vars: HashMap<String, String>,
    #[serde(default)]
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionRunReport {
    pub collection_name: String,
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub total_elapsed_ms: u128,
    pub steps: Vec<CollectionStepResult>,
}

/// Run all requests in a `.http` file sequentially, chaining extracted variables from one step to the next.
pub async fn run_collection_file(
    workspace_root: &Path,
    rel_file: &str,
    active_env: Option<&str>,
) -> Result<CollectionRunReport, String> {
    run(workspace_root, rel_file, active_env, None, &Uploads::Anywhere).await
}

/// Like [`run_collection_file`], but requests upload only the files that `uploads` allows.
pub async fn run_collection_file_with(
    workspace_root: &Path,
    rel_file: &str,
    active_env: Option<&str>,
    uploads: &Uploads,
) -> Result<CollectionRunReport, String> {
    run(workspace_root, rel_file, active_env, None, uploads).await
}

/// Like [`run_collection_file`], but requests go where `route` sends them.
pub async fn run_collection_file_recorded(
    workspace_root: &Path,
    rel_file: &str,
    active_env: Option<&str>,
    route: &RecordingRoute,
) -> Result<CollectionRunReport, String> {
    run(workspace_root, rel_file, active_env, Some(route), &Uploads::Anywhere).await
}

async fn run(
    workspace_root: &Path,
    rel_file: &str,
    active_env: Option<&str>,
    route: Option<&RecordingRoute>,
    uploads: &Uploads,
) -> Result<CollectionRunReport, String> {
    let full = workspace_root.join(rel_file);
    let raw = fs::read_to_string(&full).map_err(|e| format!("Failed to read {rel_file}: {e}"))?;
    let parsed = parse_http_file(&raw);

    // Values captured by earlier steps (`# @extract`, `client.global.set`) feed later ones.
    let mut chained_vars: HashMap<String, String> = HashMap::new();
    let mut steps = Vec::new();
    let mut passed_count = 0usize;
    let mut failed_count = 0usize;
    let started = Instant::now();

    for req in &parsed.requests {
        let ctx = RequestContext {
            workspace_root: Some(workspace_root),
            file_path: Some(&full),
            active_env,
            globals: &chained_vars,
            uploads,
        };
        let (vars, auth) = (&parsed.file_vars, &parsed.collection_auth);
        let outcome = match route {
            Some(route) => execute_request_recorded(&ctx, vars, auth, req, route).await,
            None => execute_request_in(&ctx, vars, auth, req).await,
        };
        match outcome {
            Ok(res) => {
                for (k, v) in &res.extracted_vars {
                    chained_vars.insert(k.clone(), v.clone());
                }
                let assertions_ok = res.assertions.iter().all(|a| a.passed);
                let step_passed = res.status < 400 && assertions_ok;
                if step_passed {
                    passed_count += 1;
                } else {
                    failed_count += 1;
                }
                steps.push(CollectionStepResult {
                    index: req.index,
                    name: req.name.clone(),
                    method: req.method.clone(),
                    url: req.url.clone(),
                    status: Some(res.status),
                    elapsed_ms: res.elapsed_ms,
                    passed: step_passed,
                    error: None,
                    assertions: res.assertions,
                    extracted_vars: res.extracted_vars,
                    logs: res.logs,
                });
            }
            Err(err) => {
                failed_count += 1;
                steps.push(CollectionStepResult {
                    index: req.index,
                    name: req.name.clone(),
                    method: req.method.clone(),
                    url: req.url.clone(),
                    status: None,
                    elapsed_ms: 0,
                    passed: false,
                    error: Some(err),
                    assertions: vec![],
                    extracted_vars: HashMap::new(),
                    logs: Vec::new(),
                });
            }
        }
    }

    Ok(CollectionRunReport {
        collection_name: rel_file.strip_suffix(".http").unwrap_or(rel_file).to_string(),
        total: steps.len(),
        passed: passed_count,
        failed: failed_count,
        total_elapsed_ms: started.elapsed().as_millis(),
        steps,
    })
}
