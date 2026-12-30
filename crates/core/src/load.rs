//! Load tests: many virtual users run the HTTP requests of a `.http` file at the same time.

use crate::{
    auth::fetch_oauth2_token_with,
    env::{interpolate, load_environments_for_file, resolve_var_map},
    external_import::parse_collection_for_path,
    http_file::{ParsedRequest, RequestProtocol},
    runner::{
        needs_oauth2_token, resolve_effective_headers, send_http, ExecutionResult, HttpReply, SendError, Uploads,
    },
    script::{run_response_handler, HandlerOutcome, HANDLER_RULE},
    tests_engine::{evaluate_assertions, extract_variables},
};
use hdrhistogram::Histogram;
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tokio::{
    sync::{watch, Semaphore},
    task::JoinSet,
    time::{Instant, MissedTickBehavior},
};

/// How long requests may still run after the test ends.
const GRACE: Duration = Duration::from_secs(5);
/// A script that runs longer ends the test, because it cannot be interrupted.
const MAX_SCRIPT_TIME: Duration = Duration::from_secs(5);
/// Share of the users' time spent on scripts before the results say so.
const MAX_SCRIPT_SHARE: f64 = 0.1;
/// Pause after a request that got no response, so a dead server is not hammered.
const PAUSE_WITHOUT_RESPONSE: Duration = Duration::from_millis(100);
/// Kinds of failures listed one by one; the rest are counted together.
const MAX_FAILURE_KINDS: usize = 20;
/// How late a 10 ms timer may be (95th percentile) before the results are in doubt.
const MAX_TIMER_DELAY: Duration = Duration::from_millis(20);

/// How much load, for how long, and what counts as a pass. The same names are used by
/// `# @load` lines and the command line.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadPlan {
    pub users: u32,
    /// Without the ramp.
    pub duration: Duration,
    pub ramp: Duration,
    /// For each request.
    pub timeout: Duration,
    pub max_p95_ms: Option<u64>,
    pub max_errors_percent: f64,
}

impl Default for LoadPlan {
    fn default() -> Self {
        Self {
            users: 10,
            duration: Duration::from_secs(30),
            ramp: Duration::ZERO,
            timeout: Duration::from_secs(30),
            max_p95_ms: None,
            max_errors_percent: 1.0,
        }
    }
}

impl LoadPlan {
    /// Apply one setting, such as `users` = `50` or `duration` = `60s`.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        let bad = |expected: &str| format!("{name} must be {expected}, not '{value}'");
        match name {
            "users" => self.users = whole(value, "", 1, 500).ok_or_else(|| bad("1 to 500"))? as u32,
            "duration" => {
                self.duration = seconds(value, 1, 600).ok_or_else(|| bad("1s to 600s (10m)"))?
            }
            "ramp" => self.ramp = seconds(value, 0, 300).ok_or_else(|| bad("0s to 300s (5m)"))?,
            "timeout" => self.timeout = seconds(value, 1, 60).ok_or_else(|| bad("1s to 60s"))?,
            "max-p95" if value == "none" => self.max_p95_ms = None,
            "max-p95" => {
                let ms = whole(value, "ms", 1, 600_000);
                self.max_p95_ms = Some(ms.ok_or_else(|| bad("a number of milliseconds, or none"))?)
            }
            "max-errors" => {
                let percent = value.strip_suffix('%').unwrap_or(value).trim().parse().ok();
                self.max_errors_percent =
                    percent.filter(|p| (0.0..=100.0).contains(p)).ok_or_else(|| bad("0 to 100 percent"))?
            }
            _ => {
                return Err(format!(
                    "Unknown load setting '{name}'. Use users, duration, ramp, timeout, max-p95, or max-errors"
                ))
            }
        }
        Ok(())
    }
}

fn whole(value: &str, unit: &str, min: u64, max: u64) -> Option<u64> {
    let number = value.strip_suffix(unit).unwrap_or(value).trim().parse().ok()?;
    (min..=max).contains(&number).then_some(number)
}

fn seconds(value: &str, min: u64, max: u64) -> Option<Duration> {
    let seconds = match value.strip_suffix('m') {
        Some(minutes) => minutes.trim().parse::<u64>().ok()?.checked_mul(60)?,
        None => whole(value, "s", 0, u64::MAX)?,
    };
    (min..=max).contains(&seconds).then(|| Duration::from_secs(seconds))
}

/// The `# @load` lines of a file after changing `settings` in them, as the user typed them.
/// Leaves out a setting that is the default, unless the file already had it.
pub fn changed_settings(
    lines: &[(String, String)],
    settings: &[(String, String)],
) -> Result<Vec<(String, String)>, String> {
    let mut lines = lines.to_vec();
    for (name, value) in settings {
        let value = value.trim();
        let mut plan = LoadPlan::default();
        if !value.contains("{{") {
            plan.set(name, value)?;
        }
        let is_time = matches!(name.as_str(), "duration" | "ramp" | "timeout");
        let bare = !value.is_empty() && value.chars().all(|c| c.is_ascii_digit());
        let value = if is_time && bare { format!("{value}s") } else { value.to_string() };
        let is_default = !value.contains("{{") && plan == LoadPlan::default();
        if name == "max-p95" && is_default {
            lines.retain(|(n, _)| n != name);
        } else if let Some(line) = lines.iter_mut().rev().find(|(n, _)| n == name) {
            line.1 = value;
        } else if !is_default {
            lines.push((name.clone(), value));
        }
    }
    Ok(lines)
}

/// What to test besides the plan.
#[derive(Debug, Clone, Default)]
pub struct LoadTarget<'a> {
    pub active_env: Option<&'a str>,
    /// Only this request instead of the whole file.
    pub index: Option<usize>,
    /// Hosts that may be tested besides this machine.
    pub allow_hosts: Vec<String>,
    /// Tells the user how to allow a host. `{host}` is replaced.
    pub allow_hint: &'a str,
    /// Settings that win over the file's `# @load` lines.
    pub settings: Vec<(String, String)>,
    pub uploads: Uploads,
}

/// A load test that is ready to run.
pub struct LoadTest {
    pub plan: LoadPlan,
    file: String,
    steps: Vec<Step>,
    vars: HashMap<String, String>,
    allow_hosts: Vec<String>,
    allow_hint: String,
    uploads: Uploads,
}

const TOKEN_URL: &str = "X-OAuth2-Token-Url";

struct Step {
    request: ParsedRequest,
    /// With the collection's authentication.
    headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadProgress {
    pub ramping: bool,
    pub elapsed_s: u64,
    pub total_s: u64,
    /// Since the ramp ended.
    pub requests: u64,
    pub failed: u64,
    pub requests_per_second: f64,
    pub errors_percent: f64,
    pub times: Option<Times>,
    pub steps: Vec<StepReport>,
    /// None during the ramp.
    pub last_second: Option<LastSecond>,
}

/// What ended since the previous progress.
#[derive(Debug, Clone, Serialize)]
pub struct LastSecond {
    pub requests: u64,
    pub requests_per_second: f64,
    /// None if no response came.
    pub p95_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Times {
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FailureCount {
    pub kind: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepReport {
    pub index: usize,
    pub name: String,
    pub requests: u64,
    pub failed: u64,
    pub times: Option<Times>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LimitCheck {
    pub name: String,
    pub actual: Option<f64>,
    pub limit: f64,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadReport {
    pub passed: bool,
    pub file: String,
    pub users: u32,
    /// Measured time, without the ramp.
    pub duration_s: f64,
    pub ramp_s: u64,
    pub requests: u64,
    pub failed: u64,
    pub requests_per_second: f64,
    pub errors_percent: f64,
    /// Of all responses and timeouts.
    pub times: Option<Times>,
    pub failures: Vec<FailureCount>,
    pub steps: Vec<StepReport>,
    pub checks: Vec<LimitCheck>,
    /// Requests still running when the test ended. They are not counted above.
    pub cut_off: u64,
    pub stopped_early: bool,
    pub warnings: Vec<String>,
}

impl LoadTest {
    /// Read the file and check everything that can be checked without sending a request.
    pub fn prepare(workspace_root: &Path, rel_file: &str, target: LoadTarget<'_>) -> Result<Self, String> {
        let (test, outside) = Self::read(workspace_root, rel_file, target)?;
        match outside.first() {
            None => Ok(test),
            Some((step, host)) => Err(format!("{step}: {}", test.not_allowed(host))),
        }
    }

    /// Like `prepare`, but returns the other hosts that the test would reach instead of refusing them.
    /// Run the test only after the user has agreed to every one.
    pub fn prepare_to_ask(
        workspace_root: &Path,
        rel_file: &str,
        target: LoadTarget<'_>,
    ) -> Result<(Self, Vec<String>), String> {
        let (mut test, outside) = Self::read(workspace_root, rel_file, target)?;
        let mut hosts: Vec<String> = Vec::new();
        for (_, host) in outside {
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        test.allow_hosts.extend(hosts.iter().cloned());
        Ok((test, hosts))
    }

    /// Also returns each request that goes to a host that is not allowed, with that host.
    fn read(
        workspace_root: &Path,
        rel_file: &str,
        target: LoadTarget<'_>,
    ) -> Result<(Self, Vec<(String, String)>), String> {
        let full = workspace_root.join(rel_file);
        let raw = fs::read_to_string(&full).map_err(|e| format!("Cannot read {}: {e}", full.display()))?;
        let parsed = parse_collection_for_path(Some(rel_file), &raw);

        let envs = load_environments_for_file(workspace_root, &full);
        if let Some(name) = target.active_env.filter(|name| !envs.merged.contains_key(*name)) {
            return Err(format!("No environment named '{name}'"));
        }
        let vars = resolve_var_map(&envs, target.active_env, &parsed.file_vars);

        let mut plan = LoadPlan::default();
        for (name, value) in &parsed.load {
            let value = fill(value, &vars).map_err(|missing| format!("# @load {name}: {missing}"))?;
            plan.set(name, &value).map_err(|e| format!("# @load {e}"))?;
        }
        for (name, value) in &target.settings {
            let value = fill(value, &vars).map_err(|missing| format!("{name}: {missing}"))?;
            plan.set(name, &value)?;
        }
        if parsed.requests.iter().flat_map(|r| &r.comments).any(|c| c.starts_with("# @load ")) {
            return Err("Move the # @load lines to the top of the file, before the first ###".into());
        }

        let requests: Vec<ParsedRequest> = match target.index {
            None => parsed.requests,
            Some(index) => parsed.requests.into_iter().skip(index).take(1).collect(),
        };
        if requests.is_empty() {
            return Err(match target.index {
                Some(index) => format!("Request index {index} not found"),
                None => format!("{rel_file} has no requests"),
            });
        }
        let test = Self {
            plan,
            file: rel_file.to_string(),
            steps: requests
                .into_iter()
                .map(|request| Step {
                    headers: resolve_effective_headers(&request, &parsed.collection_auth),
                    request,
                })
                .collect(),
            vars,
            allow_hosts: target.allow_hosts,
            allow_hint: target.allow_hint.to_string(),
            uploads: target.uploads,
        };
        let outside = test.check_steps()?;
        Ok((test, outside))
    }

    fn check_steps(&self) -> Result<Vec<(String, String)>, String> {
        let mut outside = Vec::new();
        let vars = self.user_vars(1, 1);
        let mut extracted: HashSet<&str> = HashSet::new();
        let mut after_script = false;
        for step in &self.steps {
            let named = |e: String| format!("{}: {e}", step.name());
            if !matches!(step.request.protocol, RequestProtocol::Http | RequestProtocol::GraphQL) {
                return Err(named("load tests support only HTTP and GraphQL".into()));
            }
            // Values from an earlier request are not known yet. A script can set any name.
            let known = |text: &str| match fill(text, &vars) {
                Err(missing) if !after_script && !extracted.contains(missing.0.as_str()) => {
                    Err(named(missing.to_string()))
                }
                other => Ok(other.ok()),
            };
            for (name, value) in &step.headers {
                known(name)?;
                known(value)?;
            }
            // The test logs in once before it starts. A value that is not known yet stays a placeholder.
            let headers: Vec<_> = step
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), fill(v, &vars).unwrap_or_else(|_| v.clone())))
                .collect();
            if needs_oauth2_token(&headers) {
                let url = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(TOKEN_URL)).map_or("", |(_, v)| v);
                let host = host_of(url).map_err(|e| named(format!("{TOKEN_URL}: {e}")))?;
                if !host_allowed(&host, &self.allow_hosts) {
                    outside.push((step.name(), host));
                }
            }
            if let Some(body) = &step.request.body {
                known(body)?;
            }
            if let Some(url) = known(&step.request.url)? {
                let host = host_of(&url).map_err(named)?;
                if !host_allowed(&host, &self.allow_hosts) {
                    outside.push((step.name(), host));
                }
            }
            extracted.extend(step.request.extracts.iter().map(|(name, _)| name.as_str()));
            after_script |= step.script().is_some();
        }
        Ok(outside)
    }

    fn check_host(&self, url: &str) -> Result<(), String> {
        let host = host_of(url)?;
        if host_allowed(&host, &self.allow_hosts) {
            return Ok(());
        }
        Err(self.not_allowed(&host))
    }

    fn not_allowed(&self, host: &str) -> String {
        format!("{host} is not allowed in load tests. {}", self.allow_hint.replace("{host}", host))
    }

    fn user_vars(&self, user: u32, round: u64) -> HashMap<String, String> {
        let mut vars = self.vars.clone();
        vars.insert("$user".into(), user.to_string());
        vars.insert("$loop".into(), round.to_string());
        vars
    }

    /// Run the test. It ends early when `stop` becomes true. `on_progress` is called every second.
    pub async fn run(
        mut self,
        stop: watch::Receiver<bool>,
        mut on_progress: impl FnMut(LoadProgress),
    ) -> Result<LoadReport, String> {
        self.fetch_tokens().await?;
        let clients: Vec<reqwest::Client> =
            (0..self.plan.users).map(|_| self.client()).collect::<Result<_, _>>()?;

        let begin = Instant::now();
        let measure_from = begin + self.plan.ramp;
        let (halt, halted) = watch::channel(false);
        let run = Arc::new(Run {
            measure_from,
            stop_at: measure_from + self.plan.duration,
            halt,
            started: AtomicU64::new(0),
            fatal: Mutex::default(),
            script_slots: Arc::new(Semaphore::new(script_threads())),
            script_micros: AtomicU64::new(0),
            stats: Mutex::new(Stats::new(self.steps.len())),
            test: self,
        });
        let plan = run.test.plan.clone();

        let timer = tokio::spawn(timer_delay(halted.clone()));
        let mut users = JoinSet::new();
        for (n, client) in clients.into_iter().enumerate() {
            let start_at = begin + plan.ramp.mul_f64(n as f64 / f64::from(plan.users));
            users.spawn(virtual_user(run.clone(), n as u32 + 1, client, start_at, halted.clone()));
        }

        let stopped_early = run.wait(stop, halted, begin, &mut on_progress).await;
        let measured = Instant::now().saturating_duration_since(measure_from);
        run.halt.send_replace(true);
        if lock(&run.fatal).is_none() {
            let all_done = async { while users.join_next().await.is_some() {} };
            let _ = tokio::time::timeout(GRACE, all_done).await;
        }
        users.shutdown().await;
        if let Some(message) = lock(&run.fatal).take() {
            return Err(message);
        }
        let busy = timer.await.is_ok_and(|delay| delay > MAX_TIMER_DELAY);
        Ok(run.report(measured, stopped_early, busy))
    }

    /// One client per user, so each has its own connections as real users do.
    fn client(&self) -> Result<reqwest::Client, String> {
        let hosts = self.allow_hosts.clone();
        let redirects = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("too many redirects");
            }
            match attempt.url().host_str() {
                Some(host) if host_allowed(host, &hosts) => attempt.follow(),
                _ => attempt.stop(),
            }
        });
        let mut client = reqwest::Client::builder().timeout(self.plan.timeout).redirect(redirects);
        if self.allow_hosts.is_empty() {
            client = client.no_proxy();
        }
        client.build().map_err(|e| e.to_string())
    }

    /// Get each OAuth2 token once, so the test does not load the login server.
    async fn fetch_tokens(&mut self) -> Result<(), String> {
        const TOKEN: &str = "X-OAuth2-Access-Token";
        let vars = self.user_vars(1, 1);
        // Follows no redirect to another host, which could get the client secret.
        let client = self.client()?;
        let mut tokens: HashMap<[String; 4], String> = HashMap::new();
        let mut steps = std::mem::take(&mut self.steps);
        for step in &mut steps {
            let setting = |name: &str| {
                let header = step.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name));
                fill(header.map_or("", |(_, v)| v), &vars)
                    .map_err(|missing| format!("{name}: {missing} before the test starts"))
            };
            if !setting("X-Auth-Type")?.eq_ignore_ascii_case("OAuth2") {
                continue;
            }
            // A token that an earlier request extracts is not known yet, but it is there.
            if setting(TOKEN).map_or(true, |token| !token.trim().is_empty()) {
                continue;
            }
            let login = [
                setting(TOKEN_URL)?,
                setting("X-OAuth2-Client-Id")?,
                setting("X-OAuth2-Client-Secret")?,
                setting("X-OAuth2-Scope")?,
            ];
            if !tokens.contains_key(&login) {
                let [url, id, secret, scope] = &login;
                let scope = Some(scope.as_str()).filter(|s| !s.is_empty());
                self.check_host(url).map_err(|e| format!("{TOKEN_URL}: {e}"))?;
                let token = fetch_oauth2_token_with(&client, url, id, secret, scope).await?;
                tokens.insert(login.clone(), token);
            }
            step.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(TOKEN));
            step.headers.push((TOKEN.into(), tokens[&login].clone()));
        }
        self.steps = steps;
        Ok(())
    }

    /// Send one request. `Err` ends the whole test.
    async fn send(
        &self,
        step: &Step,
        client: &reqwest::Client,
        vars: &HashMap<String, String>,
    ) -> Result<Outcome, String> {
        let filled = || -> Result<_, MissingValue> {
            let url = fill(&step.request.url, vars)?;
            let headers = step
                .headers
                .iter()
                .map(|(k, v)| Ok((fill(k, vars)?, fill(v, vars)?)))
                .collect::<Result<Vec<_>, MissingValue>>()?;
            let body = step.request.body.as_ref().map(|b| fill(b, vars)).transpose()?;
            Ok((url, headers, body))
        };
        let (url, headers, body) = match filled() {
            Ok(parts) => parts,
            Err(missing) => return Ok(Outcome::not_sent(missing.to_string())),
        };
        self.check_host(&url).map_err(|e| format!("{}: {e}", step.name()))?;

        if needs_oauth2_token(&headers) {
            return Ok(Outcome::not_sent("the OAuth2 access token is empty".into()));
        }

        let request = &step.request;
        let sent = Instant::now();
        let reply =
            send_http(client, &request.method, &url, &headers, body.as_deref(), &request.protocol, &self.uploads)
                .await;
        Ok(match reply {
            Ok(reply) => step.judge(reply),
            Err(SendError::Request(message)) => Outcome::not_sent(message),
            Err(SendError::Transport(e)) if e.is_timeout() => Outcome {
                time: Some(sent.elapsed()),
                failure: Some("timeout".into()),
                extracted: HashMap::new(),
                for_script: None,
            },
            Err(SendError::Transport(e)) if e.is_connect() => Outcome::not_sent("connection failed".into()),
            // Without the URL, which can hold secrets and would make every failure a different kind.
            Err(SendError::Transport(e)) => Outcome::not_sent(format!("no response: {}", root_cause(&e.without_url()))),
        })
    }
}

impl Step {
    fn name(&self) -> String {
        match self.request.name.trim() {
            "" => format!("{} {}", self.request.method, self.request.url),
            name => name.to_string(),
        }
    }

    /// The `> {% %}` script to run on the response.
    fn script(&self) -> Option<&str> {
        self.request.response_handler.as_deref().filter(|s| !s.trim().is_empty())
    }

    /// Same rule as the Collection Runner: a status of 400 or more, or a failed assert, is a failure.
    /// The script is not run here.
    fn judge(&self, reply: HttpReply) -> Outcome {
        let time = Some(reply.elapsed);
        let status = reply.status.as_u16();
        if status >= 400 {
            return Outcome { time, ..Outcome::not_sent(format!("HTTP {status}")) };
        }
        let (asserts, extracts) = (&self.request.asserts, &self.request.extracts);
        if asserts.is_empty() && extracts.is_empty() && self.script().is_none() {
            return Outcome { time, failure: None, extracted: HashMap::new(), for_script: None };
        }
        let result = reply.into_result();
        let failure = evaluate_assertions(asserts, &result)
            .into_iter()
            .find(|a| !a.passed)
            .map(|a| format!("assert failed: {}", a.rule));
        let extracted = extract_variables(extracts, &result);
        let for_script = (failure.is_none() && self.script().is_some()).then_some(result);
        Outcome { time, failure, extracted, for_script }
    }
}

struct Outcome {
    /// None if there was no response and no timeout.
    time: Option<Duration>,
    failure: Option<String>,
    /// Values for the next requests of this round.
    extracted: HashMap<String, String>,
    /// The response, if the script still has to run on it.
    for_script: Option<ExecutionResult>,
}

impl Outcome {
    fn not_sent(failure: String) -> Self {
        Self { time: None, failure: Some(failure), extracted: HashMap::new(), for_script: None }
    }

    fn add_script(&mut self, script: HandlerOutcome) {
        self.failure = script.tests.into_iter().find(|t| !t.passed).map(|t| match t.rule.as_str() {
            HANDLER_RULE => format!("script error: {}", t.detail),
            name => format!("test failed: {name}"),
        });
        self.extracted.extend(script.globals);
    }
}

/// A running test, shared by its users.
struct Run {
    test: LoadTest,
    measure_from: Instant,
    stop_at: Instant,
    /// True tells everything to stop.
    halt: watch::Sender<bool>,
    /// Requests sent since `measure_from`.
    started: AtomicU64,
    fatal: Mutex<Option<String>>,
    /// Scripts run on their own threads, and only on some of the processors. Otherwise responses
    /// would be noticed late, and the server would look slow.
    script_slots: Arc<Semaphore>,
    /// Time users have waited for scripts since `measure_from`.
    script_micros: AtomicU64,
    stats: Mutex<Stats>,
}

async fn virtual_user(
    run: Arc<Run>,
    user: u32,
    client: reqwest::Client,
    start_at: Instant,
    halted: watch::Receiver<bool>,
) {
    tokio::select! {
        () = tokio::time::sleep_until(start_at) => {}
        () = until_true(halted.clone()) => return,
    }
    for round in 1.. {
        let mut vars = run.test.user_vars(user, round);
        // What scripts can read: the values that requests of this round have stored.
        let mut stored: HashMap<String, String> = HashMap::new();
        for (index, step) in run.test.steps.iter().enumerate() {
            let now = Instant::now();
            if *halted.borrow() || now >= run.stop_at {
                return;
            }
            let measured = now >= run.measure_from;
            if measured {
                run.started.fetch_add(1, Ordering::Relaxed);
            }
            let mut outcome = match run.test.send(step, &client, &vars).await {
                Ok(outcome) => outcome,
                Err(message) => return run.fail(message),
            };
            stored.extend(outcome.extracted.clone());
            if let Some(response) = outcome.for_script.take() {
                let begin = Instant::now();
                match run.script(index, response, stored.clone()).await {
                    Ok(script) => outcome.add_script(script),
                    Err(message) => return run.fail(message),
                }
                if measured {
                    run.script_micros.fetch_add(begin.elapsed().as_micros() as u64, Ordering::Relaxed);
                }
                stored.extend(outcome.extracted.clone());
            }
            if measured {
                lock(&run.stats).add(index, &outcome);
            }
            if outcome.time.is_none() {
                tokio::time::sleep(PAUSE_WITHOUT_RESPONSE).await;
            }
            // The next requests may need values from this one.
            if outcome.failure.is_some() {
                break;
            }
            vars.extend(outcome.extracted);
        }
    }
}

impl Run {
    /// End the whole test with an error.
    fn fail(&self, message: String) {
        lock(&self.fatal).get_or_insert(message);
        self.halt.send_replace(true);
    }

    /// Run the script of a step. `Err` ends the whole test.
    async fn script(
        self: &Arc<Self>,
        step: usize,
        response: ExecutionResult,
        stored: HashMap<String, String>,
    ) -> Result<HandlerOutcome, String> {
        let run = self.clone();
        let script = move || {
            run_response_handler(run.test.steps[step].script().unwrap_or_default(), &response, &stored)
        };
        run_blocking(&self.script_slots, MAX_SCRIPT_TIME, script)
            .await
            .map_err(|e| format!("{}: its > {{% %}} script {e}", self.test.steps[step].name()))
    }

    /// Wait for the end of the test. Returns whether it was stopped before its time.
    async fn wait(
        &self,
        stop: watch::Receiver<bool>,
        halted: watch::Receiver<bool>,
        begin: Instant,
        on_progress: &mut impl FnMut(LoadProgress),
    ) -> bool {
        let second = Duration::from_secs(1);
        let mut ticks = tokio::time::interval_at(begin + second, second);
        // Two ticks in a row would show one second as empty.
        ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut previous = self.measure_from;
        let stopped = until_true(stop);
        let failed = until_true(halted);
        tokio::pin!(stopped, failed);
        loop {
            tokio::select! {
                // The last tick is due at the same moment as the end.
                biased;
                tick = ticks.tick() => {
                    on_progress(self.progress(begin, tick, previous));
                    previous = previous.max(Instant::now());
                }
                () = &mut stopped => return true,
                () = &mut failed => return true,
                () = tokio::time::sleep_until(self.stop_at) => return false,
            }
        }
    }

    fn progress(&self, begin: Instant, tick: Instant, previous: Instant) -> LoadProgress {
        let mut stats = lock(&self.stats);
        let now = Instant::now();
        let last = std::mem::replace(&mut stats.last_second, Counts::new());
        let all = &stats.all;
        LoadProgress {
            ramping: tick < self.measure_from,
            elapsed_s: (tick - begin).as_secs(),
            total_s: (self.stop_at - begin).as_secs(),
            requests: all.requests,
            failed: all.failed,
            requests_per_second: per_second(all.requests, now.saturating_duration_since(self.measure_from)),
            errors_percent: all.errors_percent(),
            times: all.times(),
            steps: self.step_reports(&stats),
            last_second: (tick > self.measure_from).then(|| LastSecond {
                requests: last.requests,
                requests_per_second: per_second(last.requests, now.saturating_duration_since(previous)),
                p95_ms: last.times().map(|t| t.p95_ms),
            }),
        }
    }

    fn step_reports(&self, stats: &Stats) -> Vec<StepReport> {
        let steps = self.test.steps.iter().zip(&stats.steps);
        steps
            .map(|(step, counts)| StepReport {
                index: step.request.index,
                name: step.name(),
                requests: counts.requests,
                failed: counts.failed,
                times: counts.times(),
            })
            .collect()
    }

    fn report(&self, measured: Duration, stopped_early: bool, busy: bool) -> LoadReport {
        let stats = lock(&self.stats);
        let plan = &self.test.plan;
        let (requests, failed) = (stats.all.requests, stats.all.failed);
        let times = stats.all.times();
        let errors_percent = stats.all.errors_percent();

        let mut checks = vec![LimitCheck {
            name: "max-errors".into(),
            actual: (requests > 0).then_some(errors_percent),
            limit: plan.max_errors_percent,
            passed: requests > 0 && errors_percent <= plan.max_errors_percent,
        }];
        if let Some(limit) = plan.max_p95_ms {
            let actual = times.as_ref().map(|t| t.p95_ms);
            checks.push(LimitCheck {
                name: "max-p95".into(),
                actual,
                limit: limit as f64,
                passed: actual.is_some_and(|p95| p95 <= limit as f64),
            });
        }
        let mut failures: Vec<FailureCount> = stats
            .failures
            .iter()
            .map(|(kind, count)| FailureCount { kind: kind.clone(), count: *count })
            .collect();
        failures.sort_by_key(|f| std::cmp::Reverse(f.count));

        let mut warnings = Vec::new();
        if busy {
            warnings.push(
                "This computer was too busy to measure well. Use fewer users or close other programs.".into(),
            );
        }
        let script_time = Duration::from_micros(self.script_micros.load(Ordering::Relaxed));
        let script_share = script_time.as_secs_f64() / (measured.as_secs_f64() * f64::from(plan.users)).max(0.001);
        if script_share > MAX_SCRIPT_SHARE {
            warnings.push(format!(
                "Users spent {:.0}% of their time waiting for > {{% %}} scripts, so they sent fewer requests. The response times do not include scripts.",
                (script_share * 100.0).min(100.0)
            ));
        }
        LoadReport {
            passed: !stopped_early && checks.iter().all(|c| c.passed),
            file: self.test.file.clone(),
            users: plan.users,
            duration_s: measured.as_secs_f64(),
            ramp_s: plan.ramp.as_secs(),
            requests,
            failed,
            requests_per_second: per_second(requests, measured),
            errors_percent,
            times,
            failures,
            steps: self.step_reports(&stats),
            checks,
            cut_off: self.started.load(Ordering::Relaxed).saturating_sub(requests),
            stopped_early,
            warnings,
        }
    }
}

struct Stats {
    all: Counts,
    /// Since the last progress.
    last_second: Counts,
    steps: Vec<Counts>,
    failures: BTreeMap<String, u64>,
}

struct Counts {
    requests: u64,
    failed: u64,
    micros: Histogram<u64>,
}

impl Stats {
    fn new(steps: usize) -> Self {
        Self {
            all: Counts::new(),
            last_second: Counts::new(),
            steps: (0..steps).map(|_| Counts::new()).collect(),
            failures: BTreeMap::new(),
        }
    }

    fn add(&mut self, step: usize, outcome: &Outcome) {
        self.all.add(outcome);
        self.last_second.add(outcome);
        self.steps[step].add(outcome);
        if let Some(kind) = &outcome.failure {
            let listed = self.failures.contains_key(kind) || self.failures.len() < MAX_FAILURE_KINDS;
            let kind = if listed { kind.as_str() } else { "other" };
            *self.failures.entry(kind.to_string()).or_default() += 1;
        }
    }
}

impl Counts {
    fn new() -> Self {
        // Up to two minutes, precise to 0.1%.
        let micros = Histogram::new_with_max(120_000_000, 3).expect("valid histogram bounds");
        Self { requests: 0, failed: 0, micros }
    }

    fn add(&mut self, outcome: &Outcome) {
        self.requests += 1;
        self.failed += u64::from(outcome.failure.is_some());
        if let Some(time) = outcome.time {
            self.micros.saturating_record(time.as_micros() as u64);
        }
    }

    fn errors_percent(&self) -> f64 {
        if self.requests == 0 { 0.0 } else { self.failed as f64 * 100.0 / self.requests as f64 }
    }

    fn times(&self) -> Option<Times> {
        let ms = |micros: u64| micros as f64 / 1000.0;
        let at = |quantile| ms(self.micros.value_at_quantile(quantile));
        (!self.micros.is_empty()).then(|| Times {
            p50_ms: at(0.50),
            p95_ms: at(0.95),
            p99_ms: at(0.99),
            max_ms: ms(self.micros.max()),
        })
    }
}

/// Run `work`, which cannot be interrupted, on its own thread once a slot is free. Waits for it no
/// longer than `limit`.
async fn run_blocking<T: Send + 'static>(
    slots: &Arc<Semaphore>,
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let slot = slots.clone().acquire_owned().await.map_err(|e| e.to_string())?;
    let running = tokio::task::spawn_blocking(move || {
        // Given back when the work ends, even if nobody waits for it any more.
        let _slot = slot;
        work()
    });
    match tokio::time::timeout(limit, running).await {
        Ok(done) => done.map_err(|e| format!("crashed: {e}")),
        Err(_) => Err(format!("ran for more than {} seconds, so the test was stopped", limit.as_secs())),
    }
}

/// How many scripts may run at once.
fn script_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get() / 2).max(1)
}

fn per_second(count: u64, time: Duration) -> f64 {
    if time.is_zero() { 0.0 } else { count as f64 / time.as_secs_f64() }
}

/// How late 10 ms timers fire (95th percentile) until `halted`. A busy computer is late, and
/// then also notices responses late.
async fn timer_delay(halted: watch::Receiver<bool>) -> Duration {
    let mut delays = Histogram::<u64>::new_with_max(60_000_000, 3).expect("valid histogram bounds");
    let halted = until_true(halted);
    tokio::pin!(halted);
    loop {
        let due = Instant::now() + Duration::from_millis(10);
        tokio::select! {
            () = &mut halted => return Duration::from_micros(delays.value_at_quantile(0.95)),
            () = tokio::time::sleep_until(due) => delays.saturating_record(due.elapsed().as_micros() as u64),
        }
    }
}

/// Never returns if the sender goes away without sending true.
async fn until_true(mut flag: watch::Receiver<bool>) {
    if flag.wait_for(|set| *set).await.is_err() {
        std::future::pending::<()>().await;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn host_of(url: &str) -> Result<String, String> {
    let parsed = reqwest::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"));
    let host = parsed.as_ref().and_then(|u| u.host_str()).ok_or("not a valid http or https URL")?;
    Ok(host.to_string())
}

fn host_allowed(host: &str, allowed: &[String]) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]") || allowed.iter().any(|h| h.eq_ignore_ascii_case(host))
}

fn root_cause(error: &dyn std::error::Error) -> String {
    match error.source() {
        Some(source) => root_cause(source),
        None => error.to_string(),
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{{{{{0}}}}} has no value")]
struct MissingValue(String);

/// Replace every `{{name}}`, also inside values. Fails if one has no value.
fn fill(text: &str, vars: &HashMap<String, String>) -> Result<String, MissingValue> {
    let mut text = text.to_string();
    for _ in 0..5 {
        if !text.contains("{{") {
            break;
        }
        let next = interpolate(&text, vars);
        if next == text {
            break;
        }
        text = next;
    }
    match first_placeholder(&text) {
        Some(name) => Err(MissingValue(name.to_string())),
        None => Ok(text),
    }
}

fn first_placeholder(text: &str) -> Option<&str> {
    text.split("{{").skip(1).find_map(|rest| {
        let name = rest.split_once("}}")?.0.trim();
        let is_name = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || "_-.$".contains(c));
        is_name.then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(settings: &[(&str, &str)]) -> Result<LoadPlan, String> {
        let mut plan = LoadPlan::default();
        settings.iter().try_for_each(|(name, value)| plan.set(name, value))?;
        Ok(plan)
    }

    /// Stands in for a stuck script: it uses no processor time and ends when the sender is dropped.
    fn stuck() -> (std::sync::mpsc::Sender<()>, impl FnOnce() + Send + 'static) {
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let work = move || {
            let _ = wait.recv();
        };
        (release, work)
    }

    #[tokio::test]
    async fn a_stuck_script_is_not_waited_for_and_keeps_its_slot() {
        let slots = Arc::new(Semaphore::new(1));
        let (release, work) = stuck();
        let error = run_blocking(&slots, Duration::ZERO, work).await.unwrap_err();
        assert_eq!(error, "ran for more than 0 seconds, so the test was stopped");
        assert_eq!(slots.available_permits(), 0);

        drop(release);
        assert_eq!(run_blocking(&slots, MAX_SCRIPT_TIME, || 7).await, Ok(7));
    }

    #[tokio::test]
    async fn stopping_does_not_wait_for_a_script() {
        let slots = Arc::new(Semaphore::new(1));
        let (release, work) = stuck();
        let user = tokio::spawn({
            let slots = slots.clone();
            async move { run_blocking(&slots, MAX_SCRIPT_TIME, work).await }
        });
        while slots.available_permits() > 0 {
            tokio::task::yield_now().await;
        }
        user.abort();
        assert!(user.await.unwrap_err().is_cancelled());
        assert_eq!(slots.available_permits(), 0);
        drop(release);
    }

    #[tokio::test]
    async fn a_crashed_script_is_an_error_and_frees_its_slot() {
        let slots = Arc::new(Semaphore::new(1));
        let error = run_blocking(&slots, MAX_SCRIPT_TIME, || panic!("no")).await.map(|()| ()).unwrap_err();
        assert!(error.starts_with("crashed: "), "{error}");
        assert_eq!(slots.available_permits(), 1);
    }

    #[test]
    fn reads_settings() {
        let all = [
            ("users", "50"),
            ("duration", "2m"),
            ("ramp", "10s"),
            ("timeout", "5"),
            ("max-p95", "500ms"),
            ("max-errors", "0.5%"),
        ];
        let expected = LoadPlan {
            users: 50,
            duration: Duration::from_secs(120),
            ramp: Duration::from_secs(10),
            timeout: Duration::from_secs(5),
            max_p95_ms: Some(500),
            max_errors_percent: 0.5,
        };
        assert_eq!(plan(&all).unwrap(), expected);
    }

    #[test]
    fn refuses_bad_settings() {
        let bad = [
            ("users", "0"),
            ("users", "501"),
            ("users", "many"),
            ("duration", "0s"),
            ("duration", "11m"),
            ("duration", "99999999999999999999m"),
            ("ramp", "301s"),
            ("timeout", "61s"),
            ("max-p95", "fast"),
            ("max-errors", "101"),
            ("max-errors", "NaN"),
            ("allow-host", "example.com"),
        ];
        for (name, value) in bad {
            let error = plan(&[(name, value)]).expect_err(&format!("{name}={value}"));
            assert!(error.contains(name), "{error}");
        }
    }

    #[test]
    fn changes_the_settings_of_a_file() {
        let pairs = |all: &[(&str, &str)]| -> Vec<(String, String)> {
            all.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
        };
        let file = pairs(&[("users", "50"), ("timeout", "5s"), ("max-p95", "500")]);
        let change = |settings: &[(&str, &str)]| changed_settings(&file, &pairs(settings));

        let form = [("users", "10"), ("duration", "60"), ("ramp", "0"), ("max-p95", "{{maxP95}}"), ("max-errors", "1")];
        let expected =
            [("users", "10"), ("timeout", "5s"), ("max-p95", "{{maxP95}}"), ("duration", "60s")];
        assert_eq!(change(&form).unwrap(), pairs(&expected));
        assert_eq!(change(&[("max-p95", "none")]).unwrap(), file[..2]);
        assert!(change(&[("users", "")]).unwrap_err().contains("users must be 1 to 500"));
    }

    #[test]
    fn fills_values_inside_values_and_reports_missing_ones() {
        let vars: HashMap<String, String> =
            [("base", "http://{{host}}/v1"), ("host", "localhost")].map(|(k, v)| (k.into(), v.into())).into();
        assert_eq!(fill("{{base}}/a", &vars).unwrap(), "http://localhost/v1/a");
        assert_eq!(fill("{{base}}/{{id}}", &vars).unwrap_err().to_string(), "{{id}} has no value");
        assert_eq!(fill(r#"{"a":{"b":{}}}"#, &vars).unwrap(), r#"{"a":{"b":{}}}"#);
    }
}
