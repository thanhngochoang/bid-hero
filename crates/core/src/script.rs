//! Runs JetBrains HTTP Client response handlers (`> {% ... %}`) with an embedded
//! JavaScript engine.
//!
//! The supported API is the subset `.http` files use in practice:
//! `client.test`, `client.assert`, `client.log`, `client.exit`,
//! `client.global.set / get / isEmpty / clear / clearAll`, and
//! `response.status`, `response.body` (parsed when the response is JSON),
//! `response.headers.valueOf / valuesOf` and `response.contentType`.

use crate::{runner::ExecutionResult, tests_engine::AssertionOutcome};
use boa_engine::{Context, Source};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Upper bound on loop iterations, so a runaway handler cannot hang a request.
const LOOP_ITERATION_LIMIT: u64 = 1_000_000;

/// Name used for failures that do not belong to a `client.test(...)` block.
pub const HANDLER_RULE: &str = "response handler";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HandlerOutcome {
    /// One entry per `client.test(...)`, plus one failure if the script itself threw.
    pub tests: Vec<AssertionOutcome>,
    /// Values written with `client.global.set(...)`, as strings.
    pub globals: HashMap<String, String>,
    /// Lines written with `client.log(...)`.
    pub logs: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawTest {
    name: String,
    passed: bool,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Default, Deserialize)]
struct RawOutcome {
    #[serde(default)]
    tests: Vec<RawTest>,
    #[serde(default)]
    globals: HashMap<String, String>,
    #[serde(default)]
    logs: Vec<String>,
    #[serde(default)]
    error: Option<String>,
}

const PRELUDE: &str = r#"
var __out = { tests: [], globals: {}, logs: [], error: null };
var __exit = {};
function __str(v) {
  if (v === undefined || v === null) return "";
  if (typeof v === "object") return JSON.stringify(v);
  return String(v);
}
var client = {
  test: function (name, fn) {
    try {
      fn();
      __out.tests.push({ name: String(name), passed: true, message: "passed" });
    } catch (e) {
      if (e === __exit) throw e;
      __out.tests.push({ name: String(name), passed: false, message: String(e && e.message !== undefined ? e.message : e) });
    }
  },
  assert: function (condition, message) {
    if (!condition) throw new Error(message === undefined ? "Assertion failed" : String(message));
  },
  log: function () {
    var parts = [];
    for (var i = 0; i < arguments.length; i++) parts.push(__str(arguments[i]));
    __out.logs.push(parts.join(" "));
  },
  exit: function () { throw __exit; },
  global: {
    set: function (name, value) {
      var v = __str(value);
      __globals[name] = v;
      __out.globals[name] = v;
    },
    get: function (name) {
      return Object.prototype.hasOwnProperty.call(__globals, name) ? __globals[name] : null;
    },
    isEmpty: function () { return Object.keys(__globals).length === 0; },
    clear: function (name) { delete __globals[name]; delete __out.globals[name]; },
    clearAll: function () {
      Object.keys(__globals).forEach(function (k) { delete __globals[k]; });
      __out.globals = {};
    }
  }
};
function __header(name) {
  var lower = String(name).toLowerCase();
  return __headers.filter(function (h) { return h[0].toLowerCase() === lower; })
                  .map(function (h) { return h[1]; });
}
var __contentType = (__header("content-type")[0] || "");
var response = {
  status: __status,
  body: (function () {
    if (__isJson || /json/i.test(__contentType)) {
      try { return JSON.parse(__body); } catch (e) { return __body; }
    }
    return __body;
  })(),
  headers: {
    valueOf: function (name) { var v = __header(name); return v.length ? v[0] : null; },
    valuesOf: function (name) { return __header(name); }
  },
  contentType: {
    mimeType: __contentType.split(";")[0].trim(),
    charset: (function () {
      var m = /charset=([^;]+)/i.exec(__contentType);
      return m ? m[1].trim() : "utf-8";
    })()
  }
};
"#;

fn build_program(script: &str, res: &ExecutionResult, globals: &HashMap<String, String>) -> String {
    let json = |v: serde_json::Value| v.to_string();
    format!(
        "var __status = {status};\nvar __body = {body};\nvar __isJson = {is_json};\n\
         var __headers = {headers};\nvar __globals = {globals};\n{PRELUDE}\n\
         try {{ (function () {{\n{script}\n}})(); }} catch (e) {{\n\
           if (e !== __exit) __out.error = String(e && e.message !== undefined ? e.message : e);\n\
         }}\nJSON.stringify(__out);",
        status = res.status,
        body = json(serde_json::Value::String(res.body.clone())),
        is_json = res.is_json,
        headers = json(serde_json::json!(res.headers)),
        globals = json(serde_json::json!(globals)),
    )
}

fn handler_failure(detail: String) -> AssertionOutcome {
    AssertionOutcome {
        rule: HANDLER_RULE.to_string(),
        passed: false,
        detail,
    }
}

/// Run a response handler script against `res`. `globals` are the values earlier
/// handlers stored; they are readable through `client.global.get`.
pub fn run_response_handler(
    script: &str,
    res: &ExecutionResult,
    globals: &HashMap<String, String>,
) -> HandlerOutcome {
    let program = build_program(script, res, globals);
    let mut context = Context::default();
    context
        .runtime_limits_mut()
        .set_loop_iteration_limit(LOOP_ITERATION_LIMIT);

    let raw = match context.eval(Source::from_bytes(program.as_bytes())) {
        Ok(value) => value
            .to_string(&mut context)
            .map(|s| s.to_std_string_escaped())
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<RawOutcome>(&s).map_err(|e| e.to_string())),
        Err(e) => Err(e.to_string()),
    };

    match raw {
        Ok(raw) => {
            let mut tests: Vec<AssertionOutcome> = raw
                .tests
                .into_iter()
                .map(|t| AssertionOutcome {
                    rule: t.name,
                    passed: t.passed,
                    detail: t.message,
                })
                .collect();
            if let Some(err) = raw.error {
                tests.push(handler_failure(err));
            }
            HandlerOutcome {
                tests,
                globals: raw.globals,
                logs: raw.logs,
            }
        }
        Err(err) => HandlerOutcome {
            tests: vec![handler_failure(err)],
            ..Default::default()
        },
    }
}
