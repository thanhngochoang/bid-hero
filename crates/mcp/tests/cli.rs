//! Runs the real binary: every MCP tool that needs no app window also works as a command.

use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bidhero-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("ws")).unwrap();
        fs::create_dir_all(dir.join("home")).unwrap();
        Self(dir)
    }

    fn ws(&self, file: &str) -> PathBuf {
        self.0.join("ws").join(file)
    }

    /// Run in the workspace folder. Returns the exit code, stdout, and stderr.
    fn run(&self, args: &[&str], stdin: &str) -> (i32, String, String) {
        let home = self.0.join("home");
        let mut child = Command::new(env!("CARGO_BIN_EXE_bid-hero-mcp"))
            .args(args)
            .current_dir(self.0.join("ws"))
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env_remove("BIDHERO_WORKSPACE")
            .env_remove("BIDHERO_READ_ONLY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // The command may finish without reading its input.
        let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
        let out = child.wait_with_output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (out.status.code().unwrap(), text(out.stdout), text(out.stderr))
    }

    fn json(&self, args: &[&str]) -> Value {
        let (code, out, err) = self.run(args, "");
        assert_eq!(code, 0, "{args:?}: {err}");
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}: {out}"))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A server that answers 404 for paths with `missing` and 200 for the rest.
fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).to_string();
            let status = if head.contains("missing") { "404 Not Found" } else { "200 OK" };
            let body = json!({ "line": head.lines().next() }).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

#[test]
fn reads_a_workspace() {
    let s = Sandbox::new("read");
    fs::write(s.ws("users.http"), "### List\nGET {{baseUrl}}/users\n").unwrap();
    fs::write(s.ws("http-client.env.json"), r#"{"dev":{"baseUrl":"http://x"}}"#).unwrap();
    fs::write(s.ws("http-client.private.env.json"), r#"{"dev":{"token":"hidden-value"}}"#).unwrap();

    assert_eq!(s.json(&["workspaces"]), json!([]));
    assert!(s.json(&["list"]).to_string().contains("users.http"));
    assert_eq!(s.json(&["show", "users.http"])["requests"][0]["name"], "List");
    let envs = s.json(&["envs"]);
    assert_eq!(envs["names"], json!(["dev"]));
    assert!(!envs.to_string().contains("hidden-value"));

    // From another folder, with the option before or after the command.
    let ws = s.0.join("ws").to_string_lossy().to_string();
    assert_eq!(s.json(&["--workspace", &ws, "envs"]), envs);
    assert_eq!(s.json(&["envs", "--workspace", &ws]), envs);
}

#[test]
fn runs_requests_and_reports_failure_in_the_exit_code() {
    let s = Sandbox::new("run");
    fs::write(s.ws("http-client.env.json"), json!({ "dev": { "baseUrl": server() } }).to_string()).unwrap();
    fs::write(s.ws("a.http"), "### One\nGET {{baseUrl}}/one\n\n### Two\nGET {{baseUrl}}/missing\n").unwrap();

    let first = s.json(&["run", "a.http", "--env", "dev"]);
    assert_eq!(first["status"], 200);
    assert!(first["body"].as_str().unwrap().contains("/one"));

    let (code, out, _) = s.run(&["run", "a.http", "--index", "1", "--env", "dev"], "");
    assert_eq!(code, 1);
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["status"], 404);

    let (code, out, _) = s.run(&["run", "a.http", "--all", "--env", "dev"], "");
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, &report["passed"], &report["failed"]), (1, &json!(1), &json!(1)));

    let (code, out, err) = s.run(&["run", "-", "--env", "dev"], "GET {{baseUrl}}/typed\n");
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("/typed"));

    let (code, _, err) = s.run(&["run", "nope.http"], "");
    assert_eq!(code, 1);
    assert!(err.contains("nope.http"), "{err}");
}

#[test]
fn writes_new_files_and_never_replaces_one() {
    let s = Sandbox::new("write");
    let read = |f: &str| fs::read_to_string(s.ws(f)).unwrap();

    assert_eq!(s.run(&["draft", "idea", "-"], "GET http://one\n").0, 0);
    let (code, _, err) = s.run(&["draft", "idea", "-"], "GET http://two\n");
    assert!(code == 1 && err.contains("already exists"), "{err}");
    assert_eq!(read("idea.http.tmp"), "GET http://one\n");

    let curl = "curl -X POST https://a.test/items -d '{}'";
    let (code, out, _) = s.run(&["import-curl", curl], "");
    assert!(code == 0 && out.contains("POST https://a.test/items"), "{out}");
    assert_eq!(s.run(&["import-curl", "-", "--draft", "idea"], curl).0, 1);
    assert_eq!(s.run(&["import-curl", "-", "--to", "items.http"], curl).0, 0);
    assert_eq!(s.run(&["import-curl", curl, "--to", "items.http"], "").0, 0);
    assert_eq!(read("items.http").matches("POST https://a.test/items").count(), 2);
    assert_eq!(s.run(&["import-curl", curl, "--to", "README.md"], "").0, 2);

    // Not text, so it cannot be appended to. It must not be replaced either.
    fs::write(s.ws("odd.http"), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(s.run(&["import-curl", curl, "--to", "odd.http"], "").0, 1);
    assert_eq!(fs::read(s.ws("odd.http")).unwrap(), [0xff, 0xfe, 0x00]);

    let spec = r#"{"openapi":"3.0.0","paths":{"/p":{"get":{"tags":["pets"]}},"/i":{"get":{"tags":["items"]}}}}"#;
    fs::write(s.ws("api.json"), spec).unwrap();
    let items = read("items.http");
    let (code, _, err) = s.run(&["import-openapi", "api.json"], "");
    assert!(code == 1 && err.contains("items.http"), "{err}");
    assert_eq!(read("items.http"), items);
    assert!(!s.ws("pets.http").exists());
    fs::remove_file(s.ws("items.http")).unwrap();
    assert_eq!(s.run(&["import-openapi", "api.json"], "").0, 0);
    assert!(s.ws("pets.http").exists() && s.ws("items.http").exists());
}

#[test]
fn read_only_blocks_every_command_that_changes_something() {
    let s = Sandbox::new("ro");
    for args in [
        &["draft", "x", "-"][..],
        &["import-curl", "curl http://a", "--draft", "x"],
        &["import-openapi", "-"],
        &["ui", "click", "req.save"],
        &["record", "-"],
    ] {
        let args = [&["--read-only"], args].concat();
        let (code, _, err) = s.run(&args, "{}");
        assert!(code == 1 && err.contains("--read-only"), "{args:?}: {err}");
    }
    assert_eq!(fs::read_dir(s.0.join("ws")).unwrap().count(), 0);
}

#[test]
fn wrong_usage_explains_itself() {
    let s = Sandbox::new("usage");
    for args in [
        &["runn", "a.http"][..],
        &["run"],
        &["run", "a.http", "--index", "x"],
        &["run", "a.http", "--all", "--index", "1"],
        &["run", "-", "--all"],
        &["list", "extra"],
        &["show", "a.http", "--env", "dev"],
        &["import-curl", "curl http://a", "--draft", "x", "--to", "y.http"],
        &["envs", "--workspace", "/no/such/folder"],
    ] {
        let (code, out, err) = s.run(args, "");
        assert!(code == 2 && out.is_empty() && !err.is_empty(), "{args:?}: {code} {out} {err}");
    }
    let (code, out, _) = s.run(&["--help"], "");
    assert_eq!(code, 0);
    for command in ["workspaces", "list", "show", "envs", "run", "draft", "import-curl", "import-openapi", "record", "snapshot", "ui"] {
        assert!(out.contains(&format!("bid-hero-mcp {command}")), "{command}");
    }
}

#[test]
fn without_a_command_it_is_still_the_mcp_server() {
    let s = Sandbox::new("server");
    let ping = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";
    for args in [&[][..], &["--workspace", ".", "--read-only"]] {
        let (code, out, _) = s.run(args, ping);
        assert_eq!((code, serde_json::from_str::<Value>(&out).unwrap()["id"].clone()), (0, json!(1)));
    }
}
