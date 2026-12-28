# Recording BidHero: guide for AI agents

Record the running BidHero window as an animated WebP by playing a script of actions. macOS only. No Screen Recording permission is needed, and requests go to a local mock server, never to real hosts.

## Before you start

1. BidHero is open, with the workspace you want to show selected. The recording always uses the workspace open in the app; a script cannot switch it.
2. **Settings > Allow recording** is on. It is off by default. Ask the user to turn it on; do not edit the settings file for them.
3. No dialog is open in BidHero.
4. You have the `bid-hero-mcp` binary: `target/release/bid-hero-mcp` in the BidHero repository, built with `cargo build --release -p bid-hero-mcp`.

Tell the user before recording: the app plays the script by itself, and ignores their mouse and keyboard in that window until it finishes.

## Record

From a shell, with no MCP setup:

```bash
/path/to/bid-hero/target/release/bid-hero-mcp record script.json --out demo.webp
```

Use `-` instead of `script.json` to read the script from stdin. `--fps 1-15` changes the frame rate (default 8).

If `bid-hero-mcp` is registered as an MCP server, call its `record_app` tool with the same `steps`. There, `output_path` must be absolute.

## Write the script

File paths are relative to the workspace. Get the real names first with the `list_collections` tool, or list the workspace's `.http` files; `index` is the zero-based position of the request in its file.

```json
{
  "steps": [
    { "action": "open_request", "file": "users.http", "index": 0 },
    { "action": "wait", "ms": 1000 },
    { "action": "send" },
    { "action": "wait", "ms": 1500 },
    { "action": "select_tab", "tab": "response_headers" },
    { "action": "wait", "ms": 1000 },
    { "action": "run_collection", "file": "users.http" },
    { "action": "wait", "ms": 2000 }
  ]
}
```

| Action | Fields | What it does |
|---|---|---|
| `open_request` | `file`, `index` (default 0) | Opens a saved request |
| `set_url` | `url` | Changes the URL on screen; not saved |
| `set_body` | `body` | Changes the body on screen; not saved |
| `select_tab` | `tab` | Request side: `params`, `auth`, `headers`, `body`, `vars`, `tests`. Response side: `response_body`, `response_headers`, `response_tests`, `request_preview` |
| `send` | none | Sends the open request and waits for the response |
| `run_collection` | `file` | Runs every request and shows the results dialog; the next step other than `wait` closes it |
| `set_theme` | `theme` | `dark`, `midnight`, or `light`, for this recording only |
| `wait` | `ms` | Holds the picture |

Each step is followed by a 0.5 s pause. Add a `wait` of 1000-2000 ms wherever the viewer has to read something.

Limits: 60 seconds, 100 steps. The mock answers with the body saved in the `.http` file, or a small JSON stub if there is none, so `set_body` does not change the response.

## Check the result

The command prints a JSON report and exits with 0 (recorded), 1 (failed or incomplete), or 2 (wrong arguments). Check `completed`: when a step fails, the file still exists but holds only the part up to that step, and `steps` has the error.

Look at the file before handing it over. It shows whatever was on screen, including the workspace name, the Git user, and any values in headers or variables.

## Errors

| Message | What to do |
|---|---|
| `Cannot reach BidHero (No such file ...)` or `(Connection refused ...)` | Open the app and have the user turn on Allow recording |
| `Cannot reach BidHero (Operation not permitted ...)` | Your shell's sandbox blocks the local socket. Run this command outside the sandbox, with the user's approval |
| `Open a workspace in BidHero before recording` | Ask the user to select a workspace |
| `Close the open dialog in BidHero before recording` | Ask the user to close it |
| `BidHero is already recording` | Wait for the other recording to finish |
| `... already exists` | Pick another file name; files are never overwritten |
| `No collection '...' in the open workspace` | Check the path and which workspace is open |
| `Only HTTP and GraphQL requests can run while recording` | Leave out WebSocket, SSE, MQTT, and gRPC requests |
| `Fetching an OAuth2 token is blocked while recording` | Pick a request that does not fetch a token |
