# Recording BidHero: guide for AI agents

Record the running BidHero window as an animated WebP by playing a script of actions. macOS only. No Screen Recording permission is needed, and requests go to a local mock server, never to real hosts unless the script lists them in `live_hosts`.

## Before you start

1. BidHero is open, with the workspace you want to show selected, or named in the script (see [Record another workspace](#record-another-workspace)). It is read from disk again when the recording begins, so new `.http` files and environment values are picked up.
2. **Settings > Allow recording** is on. It is off by default. Ask the user to turn it on; do not edit the settings file for them.
3. No dialog is open in BidHero.
4. You have the `bid-hero-mcp` binary: `target/release/bid-hero-mcp` in the BidHero repository, built with `cargo build --release -p bid-hero-mcp`.

Tell the user before recording: the app plays the script by itself, and ignores their mouse and keyboard in that window until it finishes.

### Questions the user may get

Before it starts, the app checks that it can save the file. Tell the user to look at BidHero if the command seems to wait:

- The first time, macOS asks whether BidHero may use Documents, Desktop, or Downloads.
- If that was refused before, macOS does not ask again, so BidHero opens a folder dialog. Choosing the folder there gives access to it; choosing another one saves the file there, so read `output_path` in the report.
- A script with `workspace` needs the user's agreement each time.

Each question waits 2 minutes. If it is refused or not answered, nothing is recorded.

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
| `click`, `menu` | `code` | Clicks or right-clicks a control by its code |
| `type` | `code`, `text` | Fills a field or picks a list option |
| `wait` | `ms` | Holds the picture |

Codes for `click`, `menu`, and `type` come from [agent-control.md](agent-control.md). Menus and dialogs opened this way stay open until another kind of step. Anything that writes a file, switches workspace, or changes settings fails.

Each step is followed by a 0.5 s pause. Add a `wait` of 1000-2000 ms wherever the viewer has to read something.

Limits: 60 seconds, 100 steps. The mock answers with the body saved in the `.http` file, or a small JSON stub if there is none, so `set_body` does not change the response.

## Record another workspace

By default the workspace open in the app is recorded. To record another folder, give its absolute path:

```json
{
  "workspace": "/Users/me/projects/shop-api",
  "steps": [
    { "action": "open_request", "file": "users.http" },
    { "action": "send" }
  ]
}
```

The user has to agree in a dialog that shows the path. The folder is opened for this recording only: it is not added to the workspace list, nothing in it changes, and the previous workspace and request come back afterwards. Private values of both workspaces are masked.

## Show real responses

By default nothing leaves the machine. To record what a real server answers, add its host to the script:

```json
{
  "live_hosts": ["api.example.com"],
  "steps": [
    { "action": "open_request", "file": "users.http", "index": 0 },
    { "action": "send" },
    { "action": "wait", "ms": 1500 }
  ]
}
```

- Needs **Settings > Allow live requests while recording** as well as **Allow recording**. Ask the user to turn it on; do not edit the settings file for them.
- Requests to these hosts are real: a `POST`, `PUT`, or `DELETE` changes real data, and `run_collection` sends every request in the file. Ask the user before recording against a real host.
- The host must match exactly; upper and lower case are the same. `example.com` does not cover `api.example.com`. Give plain names only: no scheme, port, path, or `*`. A listed host is live on every port.
- All other hosts still go to the mock. So does a URL whose variables have no value.
- Redirects are not followed: the 3xx response is shown.
- OAuth2 token fetches and WebSocket, SSE, MQTT, and gRPC requests stay blocked, also for these hosts.

## Secrets on screen

While recording, every value from the workspace's `http-client.private.env.json` files shows only its last 4 characters (`••••7d1e`), or only dots if it has 4 or fewer. This covers the whole window: request preview, tooltips, fields, and responses, including URL-encoded, JSON-escaped, and Basic auth forms. The request itself is sent with the real value.

**Not** masked: secrets typed straight into a `.http` file or the shared `http-client.env.json`, tokens a server returns, and a private value the server sends back in another form, such as a hash.

## Check the result

The command prints a JSON report and exits with 0 (recorded), 1 (failed or incomplete), or 2 (wrong arguments). Check `completed`: when a step fails, the file still exists but holds only the part up to that step, and `steps` has the error.

`live_hosts` in the report lists the hosts that were allowed to answer for real. If it is empty, everything in the recording is mocked: do not present it as proof of what a server does. If it is not, requests to other hosts were still mocked.

Look at the file before handing it over. It shows whatever was on screen, including the workspace name, the Git user, and any secret that is not masked (see above).

## Errors

| Message | What to do |
|---|---|
| `Cannot reach BidHero (No such file ...)` or `(Connection refused ...)` | Open the app and have the user turn on Allow recording |
| `Cannot reach BidHero (Operation not permitted ...)` | Your shell's sandbox blocks the local socket. Run this command outside the sandbox, with the user's approval |
| `Open a workspace in BidHero before recording` | Ask the user to select a workspace |
| `Close the open dialog in BidHero before recording` | Ask the user to close it |
| `The user did not agree to open ...` | Do not retry on your own; ask the user |
| `Nobody answered the question in BidHero ...` | Tell the user to look at the BidHero window, then record again |
| `BidHero is not allowed to save in ...` | Record again and have the user choose a folder in the dialog, or use another output path |
| `Cannot read the workspace ...` | The folder is gone, or macOS blocks it. In the second case, have the user add it again with **+** |
| `workspace must be an absolute path ...` | Give the full path of the folder |
| `BidHero is already recording` | Wait for the other recording to finish |
| `This script sends real requests to ...` | Ask the user to turn on Allow live requests while recording, or remove `live_hosts` |
| `Invalid live_hosts entry '...'` | Give the host name only, such as `api.example.com` |
| `Cannot read the private values in ...` | That file is not valid JSON, so its values could not be masked. Ask the user to fix it |
| `... already exists` | Pick another file name; files are never overwritten |
| `No collection '...' in the open workspace` | Check the path and which workspace is open |
| `No request is open; start with open_request` | Add an `open_request` step first |
| `Only HTTP and GraphQL requests can run while recording` | Leave out WebSocket, SSE, MQTT, and gRPC requests |
| `Fetching an OAuth2 token is blocked while recording` | Pick a request that does not fetch a token |
