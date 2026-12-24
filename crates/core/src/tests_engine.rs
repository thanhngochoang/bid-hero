use crate::runner::ExecutionResult;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssertionOutcome {
    pub rule: String,
    pub passed: bool,
    pub detail: String,
}

/// Extract `# @assert ...` and `# @extract ...` rules from raw lines preceding/inside a request block.
pub fn parse_test_directives(block_text: &str) -> (Vec<String>, Vec<(String, String)>) {
    let mut asserts = Vec::new();
    let mut extracts = Vec::new();

    for line in block_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("# @assert ")
            .or_else(|| trimmed.strip_prefix("// @assert "))
        {
            let r = rest.trim();
            if !r.is_empty() {
                asserts.push(r.to_string());
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("# @extract ")
            .or_else(|| trimmed.strip_prefix("// @extract "))
        {
            if let Some((var, expr)) = rest.split_once('=') {
                let v = var.trim();
                let e = expr.trim();
                if !v.is_empty() && !e.is_empty() {
                    extracts.push((v.to_string(), e.to_string()));
                }
            }
        }
    }

    (asserts, extracts)
}

/// Lookup a dot-separated JSON path (e.g. `json.data.0.id` or `data.id`) in `ExecutionResult.body`.
pub fn resolve_json_path(body: &str, path: &str) -> Option<String> {
    let clean = path.strip_prefix("json.").unwrap_or(path);
    let mut current: serde_json::Value = serde_json::from_str(body).ok()?;
    for seg in clean.split('.') {
        if let Ok(idx) = seg.parse::<usize>() {
            current = current.get(idx)?.clone();
        } else {
            current = current.get(seg)?.clone();
        }
    }
    match current {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s),
        other => Some(other.to_string()),
    }
}

pub fn evaluate_assertions(rules: &[String], res: &ExecutionResult) -> Vec<AssertionOutcome> {
    rules
        .iter()
        .map(|rule| evaluate_single_assertion(rule, res))
        .collect()
}

fn evaluate_single_assertion(rule: &str, res: &ExecutionResult) -> AssertionOutcome {
    let trimmed = rule.trim();

    if let Some(expected_str) = trimmed.strip_prefix("status ==").map(str::trim) {
        let expected: u16 = expected_str.parse().unwrap_or(0);
        let passed = res.status == expected;
        return AssertionOutcome {
            rule: trimmed.to_string(),
            passed,
            detail: format!("actual status: {}", res.status),
        };
    }

    if let Some(max_str) = trimmed.strip_prefix("status <").map(str::trim) {
        let max_code: u16 = max_str.parse().unwrap_or(400);
        let passed = res.status < max_code;
        return AssertionOutcome {
            rule: trimmed.to_string(),
            passed,
            detail: format!("actual status: {}", res.status),
        };
    }

    if let Some(max_ms_str) = trimmed.strip_prefix("elapsed <").map(str::trim) {
        let max_ms: u128 = max_ms_str.parse().unwrap_or(1000);
        let passed = res.elapsed_ms < max_ms;
        return AssertionOutcome {
            rule: trimmed.to_string(),
            passed,
            detail: format!("actual: {} ms", res.elapsed_ms),
        };
    }

    if let Some(needle) = trimmed.strip_prefix("body contains").map(str::trim) {
        let needle_clean = needle.trim_matches('"').trim_matches('\'');
        let passed = res.body.contains(needle_clean);
        return AssertionOutcome {
            rule: trimmed.to_string(),
            passed,
            detail: if passed {
                "matched".into()
            } else {
                format!("'{needle_clean}' not found in body")
            },
        };
    }

    if let Some(path) = trimmed.strip_suffix("exists").map(str::trim) {
        let val = resolve_json_path(&res.body, path);
        let passed = val.is_some();
        return AssertionOutcome {
            rule: trimmed.to_string(),
            passed,
            detail: val.unwrap_or_else(|| "missing".into()),
        };
    }

    if let Some((lhs, rhs)) = trimmed.split_once("==") {
        let path = lhs.trim();
        let expected = rhs.trim().trim_matches('"').trim_matches('\'');
        let actual = resolve_json_path(&res.body, path).unwrap_or_default();
        let passed = actual == expected;
        return AssertionOutcome {
            rule: trimmed.to_string(),
            passed,
            detail: format!("actual: {actual}"),
        };
    }

    AssertionOutcome {
        rule: trimmed.to_string(),
        passed: false,
        detail: "Unsupported assertion syntax".to_string(),
    }
}

pub fn extract_variables(
    extracts: &[(String, String)],
    res: &ExecutionResult,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (var_name, expr) in extracts {
        if let Some(hdr_name) = expr.strip_prefix("header.") {
            if let Some((_, val)) = res
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(hdr_name.trim()))
            {
                out.insert(var_name.clone(), val.clone());
            }
        } else if let Some(val) = resolve_json_path(&res.body, expr) {
            out.insert(var_name.clone(), val);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_assertions_and_extracts_json_vars() {
        let res = ExecutionResult {
            status: 200,
            status_text: "OK".into(),
            elapsed_ms: 45,
            size_bytes: 40,
            headers: vec![("X-Request-Id".into(), "req-99".into())],
            body: r#"{"token":"abc-123","user":{"role":"admin"}}"#.into(),
            is_json: true,
            assertions: vec![],
            extracted_vars: HashMap::new(),
            logs: Vec::new(),
        };

        let rules = vec![
            "status == 200".into(),
            "elapsed < 500".into(),
            "json.token exists".into(),
            "json.user.role == \"admin\"".into(),
            "body contains \"abc-123\"".into(),
        ];
        let outcomes = evaluate_assertions(&rules, &res);
        assert!(outcomes.iter().all(|o| o.passed));

        let extracted = extract_variables(
            &[
                ("authToken".into(), "json.token".into()),
                ("reqId".into(), "header.x-request-id".into()),
            ],
            &res,
        );
        assert_eq!(extracted.get("authToken").unwrap(), "abc-123");
        assert_eq!(extracted.get("reqId").unwrap(), "req-99");
    }
}
