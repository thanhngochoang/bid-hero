use crate::{
    http_file::parse_http_file,
    runner::execute_request,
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
    let full = workspace_root.join(rel_file);
    let raw = fs::read_to_string(&full).map_err(|e| format!("Failed to read {rel_file}: {e}"))?;
    let parsed = parse_http_file(&raw);

    let mut chained_vars = parsed.file_vars.clone();
    let mut steps = Vec::new();
    let mut passed_count = 0usize;
    let mut failed_count = 0usize;
    let started = Instant::now();

    for req in &parsed.requests {
        match execute_request(
            Some(workspace_root),
            active_env,
            &chained_vars,
            &parsed.collection_auth,
            req,
        )
        .await
        {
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
