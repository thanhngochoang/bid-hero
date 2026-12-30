//! Load tests: the `load` command and the `load_test` tool.

use crate::{collection_file, read_only_error, resolve_workspace, uploads, ServerConfig};
use http_client_core::load::{LoadPlan, LoadProgress, LoadReport, LoadTarget, LoadTest, Times};
use serde_json::{json, Value};
use std::{fmt::Write as _, io::Write as _, time::Duration};
use tokio::sync::watch;

/// An agent's test must fit in the time it waits for a tool.
const TOOL_MAX_TIME: Duration = Duration::from_secs(60);
const TOOL_MAX_USERS: u32 = 100;

#[derive(Debug, Default, PartialEq)]
struct Options {
    file: String,
    env: Option<String>,
    index: Option<usize>,
    allow_hosts: Vec<String>,
    json: bool,
    settings: Vec<(String, String)>,
}

/// Returns the process exit code: 0 passed, 1 failed or could not run, 2 wrong usage.
pub async fn run(args: &[String], mut cfg: ServerConfig) -> i32 {
    let opts = match parse(args, &mut cfg) {
        Ok(opts) => opts,
        Err(e) => {
            eprintln!("{e}\nRun `bid-hero-mcp --help` for usage.");
            return 2;
        }
    };
    match test(&opts, &cfg).await {
        Ok(report) => {
            let text = if opts.json {
                serde_json::to_string_pretty(&report).unwrap_or_default()
            } else {
                table(&report)
            };
            // Not println!, which panics when a reader such as `head` stops early.
            let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
            i32::from(!report.passed)
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

async fn test(opts: &Options, cfg: &ServerConfig) -> Result<LoadReport, String> {
    if cfg.read_only {
        return Err(read_only_error("load"));
    }
    let workspace = match &cfg.default_workspace {
        Some(dir) => dir.clone(),
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let target = LoadTarget {
        active_env: opts.env.as_deref(),
        index: opts.index,
        allow_hosts: opts.allow_hosts.clone(),
        allow_hint: "To allow it, add --allow-host {host}",
        settings: opts.settings.clone(),
        uploads: Default::default(),
    };
    let test = LoadTest::prepare(&workspace, &opts.file, target)?;
    eprintln!("{} users for {} s. Ctrl+C stops early.", test.plan.users, test.plan.duration.as_secs());

    let (stop, stopped) = watch::channel(false);
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("Stopping...");
            stop.send_replace(true);
            // Keep the sender: without it, the test would only see that it is gone.
            std::future::pending::<()>().await;
        }
    });
    test.run(stopped, |p| eprintln!("{}", progress_line(&p))).await
}

fn progress_line(p: &LoadProgress) -> String {
    let phase = if p.ramping { "ramp" } else { "test" };
    format!("{phase} {:>3}/{} s   {} requests   {} failed", p.elapsed_s, p.total_s, p.requests, p.failed)
}

fn parse(args: &[String], cfg: &mut ServerConfig) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--workspace" => cfg.default_workspace = Some(value()?.into()),
            "--read-only" => cfg.read_only = true,
            "--env" => opts.env = Some(value()?),
            "--index" => {
                let v = value()?;
                opts.index = Some(v.parse().map_err(|_| format!("--index must be 0 or more, not '{v}'"))?);
            }
            "--allow-host" => opts.allow_hosts.push(host(&value()?)?),
            "--json" => opts.json = true,
            "--users" | "--duration" | "--ramp" | "--timeout" | "--max-p95" | "--max-errors" => {
                let (name, value) = (&arg[2..], value()?);
                LoadPlan::default().set(name, &value).map_err(|e| format!("--{e}"))?;
                opts.settings.push((name.to_string(), value));
            }
            flag if flag.starts_with("--") => return Err(format!("Unexpected option {flag}")),
            _ => files.push(arg.clone()),
        }
    }
    match <[String; 1]>::try_from(files) {
        Ok([file]) => opts.file = file,
        Err(_) => return Err("load needs one .http file".into()),
    }
    Ok(opts)
}

/// An exact host name, as it appears in a URL.
fn host(name: &str) -> Result<String, String> {
    let name = name.trim();
    let ok = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || ".-_[]:".contains(c));
    let has_port = !name.starts_with('[') && name.contains(':');
    if ok && !has_port {
        Ok(name.to_string())
    } else {
        Err(format!("'{name}' is not a host name. Write it without scheme, port, path, or *"))
    }
}

/// The hosts in `BIDHERO_LOAD_HOSTS`, separated by commas.
pub fn hosts_from_env(list: &str) -> Vec<String> {
    list.split(',').map(str::trim).filter(|h| !h.is_empty()).map(str::to_string).collect()
}

pub fn tool_definition() -> Value {
    json!({
        "name": "load_test",
        "description": "Run a .http collection, or one of its requests, with many virtual users at once and report requests per second, response times, and failures. Really sends all the requests. Works for this computer's own servers; the user allows other hosts with BIDHERO_LOAD_HOSTS in the MCP configuration. `# @load name = value` lines at the top of the file give the defaults. At most 100 users, and 60 seconds with the ramp; answers when the test is over.",
        "inputSchema": {
            "type": "object",
            "required": ["rel_file"],
            "properties": {
                "workspace_path": { "type": "string" },
                "rel_file": { "type": "string", "description": "Relative path to .http file." },
                "request_index": { "type": "integer", "description": "Zero-based index to test one request (default: all, in order)." },
                "active_env": { "type": "string", "description": "Optional environment name (e.g. dev)." },
                "users": { "type": "integer", "description": "Virtual users, 1-100 (default 10)." },
                "duration_s": { "type": "integer", "description": "Measured seconds, without the ramp (default 30)." },
                "ramp_s": { "type": "integer", "description": "Seconds over which the users start (default 0)." },
                "max_p95_ms": { "type": "integer", "description": "Fail if the 95th percentile response time is higher." },
                "max_errors_percent": { "type": "number", "description": "Fail if more requests fail (default 1)." }
            }
        }
    })
}

pub async fn call_tool(args: &Value, cfg: &ServerConfig) -> Result<String, String> {
    if cfg.read_only {
        return Err(read_only_error("load_test"));
    }
    let workspace = resolve_workspace(args, cfg)?;
    let file = args["rel_file"].as_str().ok_or("Missing required argument: rel_file")?;
    collection_file(&workspace, file, cfg)?;
    let index = match &args["request_index"] {
        Value::Null => None,
        index => Some(index.as_u64().ok_or("request_index must be 0 or more")? as usize),
    };
    let names = [
        ("users", "users"),
        ("duration_s", "duration"),
        ("ramp_s", "ramp"),
        ("max_p95_ms", "max-p95"),
        ("max_errors_percent", "max-errors"),
    ];
    let settings = names
        .iter()
        .filter(|(arg, _)| !args[*arg].is_null())
        .map(|(arg, name)| {
            let value = args[*arg].as_str().map_or_else(|| args[*arg].to_string(), str::to_string);
            (name.to_string(), value)
        })
        .collect();
    let target = LoadTarget {
        active_env: args["active_env"].as_str(),
        index,
        allow_hosts: cfg.load_hosts.clone(),
        allow_hint: "Only the user can allow it: add {host} to BIDHERO_LOAD_HOSTS in the \"env\" of the MCP configuration, then restart the server",
        settings,
        uploads: uploads(Some(&workspace), cfg),
    };
    let test = LoadTest::prepare(&workspace, file, target)?;
    if test.plan.users > TOOL_MAX_USERS || test.plan.duration + test.plan.ramp > TOOL_MAX_TIME {
        return Err(format!(
            "This tool runs at most {TOOL_MAX_USERS} users and {} seconds including the ramp. Use smaller values, or ask the user to run `bid-hero-mcp load` in a terminal",
            TOOL_MAX_TIME.as_secs()
        ));
    }
    let (_stop, stopped) = watch::channel(false);
    let report = test.run(stopped, |_| {}).await?;
    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
}

fn table(r: &LoadReport) -> String {
    let mut out = String::new();
    let _ = write_table(&mut out, r);
    out
}

fn write_table(out: &mut String, r: &LoadReport) -> std::fmt::Result {
    writeln!(out, "{}   {} users   {:.0} s\n", r.file, r.users, r.duration_s)?;
    writeln!(out, "Requests   {:>8}   ({:.0}/s)", r.requests, r.requests_per_second)?;
    writeln!(out, "Failed     {:>8}   ({:.2}%)", r.failed, r.errors_percent)?;
    for f in &r.failures {
        writeln!(out, "           {:>8}   {}", f.count, f.kind)?;
    }
    if r.cut_off > 0 {
        writeln!(out, "Cut off    {:>8}   still running at the end, not counted", r.cut_off)?;
    }
    if let Some(Times { p50_ms, p95_ms, p99_ms, max_ms }) = &r.times {
        let [p50, p95, p99, max] = [p50_ms, p95_ms, p99_ms, max_ms].map(|t| ms(*t));
        writeln!(out, "Time (ms)  p50 {p50}   p95 {p95}   p99 {p99}   max {max}")?;
    }
    if r.steps.len() > 1 {
        let width = r.steps.iter().map(|s| s.name.chars().count()).max().unwrap_or(0).clamp(7, 50);
        writeln!(out, "\n{:<width$} {:>8} {:>8} {:>8} {:>8}", "Request", "Count", "Failed", "p50", "p95")?;
        for s in &r.steps {
            let (p50, p95) = s.times.as_ref().map_or(("-".into(), "-".into()), |t| (ms(t.p50_ms), ms(t.p95_ms)));
            let name: String = s.name.chars().take(width).collect();
            writeln!(out, "{name:<width$} {:>8} {:>8} {p50:>8} {p95:>8}", s.requests, s.failed)?;
        }
    }
    writeln!(out)?;
    for warning in &r.warnings {
        writeln!(out, "Warning: {warning}")?;
    }
    let mut verdict = vec![if r.passed { "PASS" } else { "FAIL" }.to_string()];
    if r.stopped_early {
        verdict.push("stopped early".into());
    }
    for c in &r.checks {
        let (label, unit) = if c.name == "max-p95" { ("p95", " ms") } else { ("errors", "%") };
        let sign = if c.passed { "<=" } else { ">" };
        verdict.push(match c.actual {
            Some(actual) => format!("{label} {}{unit} {sign} {}{unit}", short(actual), short(c.limit)),
            None => format!("{label}: nothing to measure"),
        });
    }
    writeln!(out, "{}", verdict.join("   "))
}

fn ms(value: f64) -> String {
    if value < 10.0 { format!("{value:.1}") } else { format!("{value:.0}") }
}

/// Up to two decimals, so that a value just over its limit does not look equal to it.
fn short(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(line: &str) -> Result<Options, String> {
        let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        parse(&args, &mut ServerConfig::default())
    }

    #[test]
    fn parses_the_command_line() {
        let opts = parse_words(
            "orders.http --users 5 --max-p95 200 --env dev --index 1 --allow-host a.example.com --allow-host b.example.com --json",
        );
        let expected = Options {
            file: "orders.http".into(),
            env: Some("dev".into()),
            index: Some(1),
            allow_hosts: vec!["a.example.com".into(), "b.example.com".into()],
            json: true,
            settings: vec![("users".into(), "5".into()), ("max-p95".into(), "200".into())],
        };
        assert_eq!(opts, Ok(expected));

        let wrong = [
            "",
            "a.http b.http",
            "a.http --users 0",
            "a.http --users",
            "a.http --speed 1",
            "a.http --allow-host https://a.example.com",
            "a.http --allow-host a.example.com:8080",
            "a.http --allow-host *",
        ];
        for line in wrong {
            assert!(parse_words(line).is_err(), "{line}");
        }
    }

    #[test]
    fn shows_the_result_as_a_table() {
        let times = Some(Times { p50_ms: 4.21, p95_ms: 388.4, p99_ms: 611.0, max_ms: 1204.0 });
        let step = |name: &str| http_client_core::load::StepReport {
            index: 0,
            name: name.into(),
            requests: 50,
            failed: 1,
            times: times.clone(),
        };
        let check = |name: &str, actual, limit, passed| http_client_core::load::LimitCheck {
            name: name.into(),
            actual,
            limit,
            passed,
        };
        let text = table(&LoadReport {
            passed: false,
            file: "orders.http".into(),
            users: 50,
            duration_s: 60.0,
            ramp_s: 0,
            requests: 100,
            failed: 2,
            requests_per_second: 1.7,
            errors_percent: 2.0,
            times: times.clone(),
            failures: vec![http_client_core::load::FailureCount { kind: "HTTP 500".into(), count: 2 }],
            steps: vec![step("Login"), step("Đặt hàng")],
            checks: vec![check("max-errors", Some(2.0), 1.0, false), check("max-p95", Some(388.4), 500.0, true)],
            cut_off: 0,
            stopped_early: false,
            warnings: vec![],
        });
        for line in ["p50 4.2   p95 388   p99 611   max 1204", "2   HTTP 500", "FAIL   errors 2% > 1%   p95 388.4 ms <= 500 ms"] {
            assert!(text.contains(line), "{line}\n---\n{text}");
        }
    }
}
