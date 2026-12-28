//! `bid-hero-mcp record <script.json> [--out <file.webp>] [--fps <n>]`: the `record_app` tool
//! without an MCP client.

use http_client_core::recording::{request_recording, socket_path, RecordRequest};
use std::path::Path;

const USAGE: &str = "Usage: bid-hero-mcp record <script.json | -> [--out <file.webp>] [--fps <1-15>]";

/// Returns the process exit code: 0 recorded, 1 failed, 2 wrong usage.
pub async fn run(args: &[String]) -> i32 {
    let request = std::env::current_dir()
        .map_err(|e| e.to_string())
        .and_then(|cwd| build_request(args, &cwd, read_script));
    let request = match request {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    match request_recording(&socket_path(), &request).await {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            i32::from(!report.completed)
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn read_script(name: &str) -> Result<String, String> {
    if name == "-" {
        return std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string());
    }
    std::fs::read_to_string(name).map_err(|e| format!("Cannot read {name}: {e}"))
}

/// Build the request from the arguments. `read` loads the script; paths are taken relative to `cwd`.
fn build_request(
    args: &[String],
    cwd: &Path,
    read: impl Fn(&str) -> Result<String, String>,
) -> Result<RecordRequest, String> {
    let (mut script, mut out, mut fps) = (None, None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--out" => out = Some(value()?),
            "--fps" => {
                let v = value()?;
                fps = Some(v.parse().map_err(|_| format!("--fps must be a number, not '{v}'"))?);
            }
            flag if flag.starts_with("--") => return Err(format!("Unknown option {flag}\n{USAGE}")),
            name if script.is_none() => script = Some(name),
            extra => return Err(format!("Unexpected argument {extra}\n{USAGE}")),
        }
    }
    let mut request = RecordRequest::from_json(&read(script.ok_or(USAGE)?)?)?;
    if let Some(out) = out {
        request.output_path = Some(out.into());
    }
    // The app has its own working directory, so send it an absolute path.
    request.output_path = request.output_path.map(|p| cwd.join(p));
    if fps.is_some() {
        request.fps = fps;
    }
    request.validate()?;
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(args: &[&str]) -> Result<RecordRequest, String> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        build_request(&args, Path::new("/work"), |name| {
            assert_eq!(name, "demo.json");
            Ok(r#"{"steps":[{"action":"send"}],"output_path":"in-script.webp","fps":5}"#.into())
        })
    }

    #[test]
    fn flags_override_the_script_and_relative_paths_resolve_against_the_cwd() {
        let req = build(&["demo.json", "--out", "clips/a.webp", "--fps", "10"]).unwrap();
        assert_eq!(req.output_path.unwrap(), Path::new("/work/clips/a.webp"));
        assert_eq!(req.fps, Some(10));

        let req = build(&["demo.json"]).unwrap();
        assert_eq!(req.output_path.unwrap(), Path::new("/work/in-script.webp"));
        assert_eq!(req.fps, Some(5));
    }

    #[test]
    fn wrong_arguments_are_reported() {
        assert!(build(&[]).unwrap_err().contains("Usage"));
        assert!(build(&["demo.json", "--out"]).unwrap_err().contains("--out"));
        assert!(build(&["demo.json", "--speed", "2"]).unwrap_err().contains("--speed"));
        assert!(build(&["demo.json", "--fps", "99"]).unwrap_err().contains("fps"));
    }
}
