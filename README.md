# BidHero

[![Build & Release](https://github.com/thanhngochoang/bid-hero/actions/workflows/build-dmg.yml/badge.svg)](https://github.com/thanhngochoang/bid-hero/actions/workflows/build-dmg.yml)
[![Release](https://img.shields.io/github/v/release/thanhngochoang/bid-hero?include_prereleases&label=Release)](https://github.com/thanhngochoang/bid-hero/releases)
[![Downloads](https://img.shields.io/github/downloads/thanhngochoang/bid-hero/total?label=Downloads)](https://github.com/thanhngochoang/bid-hero/releases)
[![License](https://img.shields.io/github/license/thanhngochoang/bid-hero?label=License)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#ci--cross-platform-releases)
[![Built with Rust + Tauri v2](https://img.shields.io/badge/Built%20with-Rust%20%2B%20Tauri%20v2-orange)](#tech-stack)
[![GitHub Stars](https://img.shields.io/github/stars/thanhngochoang/bid-hero?style=flat)](https://github.com/thanhngochoang/bid-hero/stargazers)
[![GitHub Issues](https://img.shields.io/github/issues/thanhngochoang/bid-hero)](https://github.com/thanhngochoang/bid-hero/issues)

**BidHero** is a lightweight, offline-first, cross-platform **API client** built with **Rust** and **Tauri v2**. Designed as a fast, Git-friendly **alternative to Postman, Insomnia, and Bruno**, BidHero stores collections natively as standard **`.http` files** with zero cloud lock-in—supporting **REST, GraphQL, gRPC, WebSocket, SSE, and MQTT**, plus **cURL import**, **OpenAPI**, **OAuth 2.0 / Digest / AWS SigV4**, **Collection Runner**, and a built-in **Mock Server** on macOS, Windows, and Linux.

**[Website](https://thanhngochoang.github.io/bid-hero/)** · **[Download](https://github.com/thanhngochoang/bid-hero/releases/latest)** · **[Changelog](CHANGELOG.md)**

[![BidHero sending requests and running a collection](site/demo.webp)](https://thanhngochoang.github.io/bid-hero/)

---

## Screenshots

### Dark Theme — Request Builder & Response Inspector
![BidHero Dark Theme](docs/screenshots/bidhero-dark.png)

### Light Theme — Resolved HTTP Request Preview
![BidHero Light Theme](docs/screenshots/bidhero-light.png)

---

## Key Features

### Multi-Protocol Request Builder
- **Methods & Protocols**: `GET`, `QUERY`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`, **WebSocket (`WS`)**, **SSE**, **gRPC**, and **MQTT**.
- **Postman / Bruno-Style Tabs**:
  - **Params**: Bidirectional query parameter sync with the URL bar.
  - **Auth**: `No Auth`, `Bearer Token`, `Basic Auth`, `API Key`, `OAuth 2.0`, `Digest Auth`, and `AWS SigV4`.
  - **Headers**: Key-value header editor with variable support.
  - **Body**: `none`, `JSON`, `form-data` (multipart with file uploads), `x-www-form-urlencoded`, `GraphQL`, and `raw`.
  - **Tests**: `# @assert` / `# @extract` rules and JetBrains-style `> {% ... %}` response handlers (`client.test`, `client.assert`, `client.global.set`), with pass/fail badges in the response panel.
  - **Variables**: File-level `@var = value` definitions.
- **Variable Autocomplete & Live Preview**: Type `{{` in URL, Params, Auth, Headers, or Body fields to autocomplete Environment and Collection variables with live value previews. Hover the URL bar or open the **Request** tab in the right panel to inspect the resolved request.

### Collections, Variants & `.http` Storage
- **Standard `.http` Files**: Two-way read/write for `.http` files (`###` request blocks, `@var = value`, `http-client.env.json`, `http-client.private.env.json`).
- **Multi-Format Workspace Mode**: Configure each workspace in **Settings** to work natively with **`.http`**, **`.bru` (Bruno)**, **`.json`**, **`.yaml`/`.yml`**, or **`Auto`** without forcing file conversion.
- **Collections & Request Variants**: Collapse/expand collections, group multiple parameter/payload variants under a request, and organize via Drag & Drop or Right-Click Context Menu (`View Raw .http`, duplicate, delete).
- **Drafts (`*.http.tmp`)**: Scratchpad requests stay local and are automatically gitignored (or stored in a custom Drafts directory configured in **Settings**).

---

## Migrate & Import From Other Tools

BidHero supports migrating from (and reading directly in-place via Workspace Format Settings) the following tools and formats:

| Source Tool / Format | File / Input | Import / Migrate | Native Workspace Mode |
| --- | --- | --- | --- |
| **VS Code REST Client / IntelliJ HTTP Client** | `.http`, `http-client.env.json` | Native | Yes (Default) |
| **Bruno** | `.bru` | Yes (via `Auto` / `.bru`) | Yes (`.bru` / `Auto`) |
| **Postman** | Collection v2.x (`.json`), Environment (`.json`) | Yes (Import JSON/YAML) | Yes (`.json` / `Auto`) |
| **Insomnia** | Export (`.json`, `.yaml`, `.yml`) | Yes (Import JSON/YAML) | Yes (`.json` / `.yaml` / `Auto`) |
| **OpenAPI / Swagger** | 3.x / 2.0 Spec (`.json`, `.yaml`, `.yml`) | Yes (Import JSON/YAML) | Yes (`.json` / `.yaml` / `Auto`) |
| **cURL** | Chrome DevTools / CLI `curl` command | Yes (`Import cURL`) | — |
| **BidHero Bundles** | `.bid` (zipped `.http` archive) | Yes (Export / Import `.bid`) | — |

### Runner, Mock Server & Environments
- **Collection Runner**: Execute requests in a collection sequentially and inspect aggregated pass/fail results.
- **Load Test**: Run a `.http` file with up to 500 virtual users from the app with live charts, or from the command line, with response times, error rate, and pass/fail limits for CI. See [docs/load-test.md](docs/load-test.md).
- **Built-in Mock Server**: Spin up a local mock HTTP server directly from the app for offline API development and testing.
- **Visual Environments**: Manage `Shared (Git)` (`http-client.env.json`) and `Private (Local only)` (`http-client.private.env.json`) variables in a key-value table.
- **Themes**: Built-in **Dark**, **Midnight Blue**, and **Light** themes in **Settings**.

### Git Sync & Local-Only Mode
- **Anonymous**: Work without opening a folder. Requests are saved as `.http` files in the app's own folder (macOS: `~/Library/Application Support/bid-hero/anonymous`) and are still there next time.
- **Multi-Workspace**: Switch or add multiple project folders from the header split button, and close one with ✕ (its files stay on disk).
- **Unified Git Sync Pill**: Displays active branch, author avatar/name, ahead/behind commit counts, and changed file count. Run **Pull / Commit & Push** directly from the UI.
- **Conflict Resolver**: Built-in merge conflict resolution (`Mine`, `Theirs`, `Keep Both`, `Abort Merge`) when `git pull` hits conflicts in `.http` files.
- **Local-Only Mode**: Point BidHero at any project repository without tracking `.http` files in Git when you want a purely local workflow.

### Responsive Ergonomic UI
- **Single-Row Adaptive Header**: Compact top bar with split buttons for Workspaces and Environments, Git status pill, and quick access to Settings & Shortcuts.
- **Collapsible Panels**: Toggle or drag-resize the left sidebar and right response/preview panel via slim divider handles.

---

## Keyboard Shortcuts

| Action | Shortcut |
| --- | --- |
| Send Request | `⌘ / Ctrl + ↵` |
| Save Collection / Draft | `⌘ / Ctrl + S` |
| New Request | `⌘ / Ctrl + N` |
| Import cURL | `⌘ / Ctrl + I` |
| Focus URL Bar | `⌘ / Ctrl + L` |
| Filter Requests | `⌘ / Ctrl + K` |
| Git Sync | `⌘ / Ctrl + G` |
| Environments | `⌘ / Ctrl + E` |
| Settings | `⌘ / Ctrl + ,` |
| Shortcuts Help | `?` |
| Close Modal / Menu | `Esc` |

---

## Workspace Layout

```text
your-api-project/
├── .gitignore                      # Automatically ignores *.http.tmp & private env
├── http-client.env.json            # Shared environments (dev, staging, prod)
├── http-client.private.env.json    # Local-only secrets (gitignored)
├── auth.http                       # Auth collection
└── users.http                      # Users collection
```

---

## Project Architecture

```text
bid-hero/
├── crates/core/        # Rust core engine (.http parser/writer, curl, OpenAPI, auth, runner, mock server, git, .bid bundle)
├── crates/mcp/         # MCP stdio server and command line for AI agents (bid-hero-mcp)
├── src-tauri/          # Tauri v2 desktop shell, native dialogs (rfd), IPC commands
├── src/                # TypeScript + Vite frontend & CSS theme system
└── .github/workflows/  # Cross-platform CI release workflow
```

### Tech Stack
- **Core Engine**: Rust (`reqwest`, `tokio`, `tokio-tungstenite`, `rumqttc`, `serde`, `serde_yaml`, `zip`, `shell-words`, `sha2`, `hmac`, `md-5`)
- **Desktop Shell**: Tauri v2
- **Frontend**: TypeScript, Vite, CSS Custom Properties

---

## Getting Started

### Prerequisites
- **Rust** (`rustc` / `cargo`)
- **Node.js** (v20+ recommended) & `npm`
- **Linux only**: `libwebkit2gtk-4.1-dev`, `libappindicator3-dev`, `librsvg2-dev`, `patchelf`, `libssl-dev`

### Run in Development

```bash
npm install
npm run tauri dev
```

### Run Tests & Build

```bash
# Run Rust core unit tests
cargo test -p http-client-core

# Typecheck / build frontend
npm run build

# Build native desktop installer
npm run tauri build
```

---

## MCP Server and Command Line for AI Agents

BidHero includes **`bid-hero-mcp`** (`crates/mcp`), a lightweight **stdio MCP server** so AI coding agents (Claude Code, Cursor, Antigravity, Codex, etc.) can inspect `.http` collections, run API requests/collections against local environments without exposing `http-client.private.env.json` secrets, and create `.http.tmp` drafts.

### Build & Configure

```bash
cargo build --release -p bid-hero-mcp
```

Add to your MCP client config (e.g. `mcp_config.json` / `.mcp.json`):

```json
{
  "mcpServers": {
    "bid-hero": {
      "command": "/path/to/bid-hero/target/release/bid-hero-mcp",
      "args": ["--workspace", "/path/to/your-api-project"]
    }
  }
}
```

> Pass `--read-only` in `args` to disable mutating tools (`create_draft`, `import_curl` with save, `import_openapi`), `record_app`, `ui_action`, and `load_test`.
>
> With `--workspace`, the tools stay in that folder: another `workspace_path` is refused, and files are written only inside it. They read only `.http`, `.http.tmp`, and `.bru` files there or in the drafts folder, and requests upload only files from the workspace, never `http-client.private.env.json` or hidden files.

**Available Tools**: `list_workspaces`, `list_collections`, `read_collection`, `list_environments`, `run_request`, `run_collection`, `load_test`, `create_draft`, `import_curl`, `import_openapi`, `record_app`, `ui_snapshot`, `ui_action`.

### Command Line (Without MCP)

Every tool is also a shell command, for agents or machines where MCP servers are not allowed:

```bash
cargo install --path crates/mcp
bid-hero-mcp list
bid-hero-mcp run users.http --index 0 --env dev
bid-hero-mcp run users.http --all --env dev
bid-hero-mcp load users.http --users 50 --duration 60s
```

`run` and `load` really send the requests. See [docs/cli.md](docs/cli.md) for all commands and a snippet for your `CLAUDE.md`.

### See and Use the App (macOS)

Every button and field has a short code, such as `req.send`. An AI agent can take a picture of the open window, get a list of the controls with layout problems (covered, cut off, or overflowing), and use them:

```bash
bid-hero-mcp snapshot --out ui.png --labels
bid-hero-mcp ui click req.send
bid-hero-mcp ui type req.url "https://api.example.com/users"
```

Turn on **Settings > Allow agent control** first (off by default). Outside a recording this is the real app: Send reaches the real server and Save writes the file. Deleting, closing a workspace, Git changes, and saving Settings are left to you. See [docs/agent-control.md](docs/agent-control.md).

### Record the App (macOS)

`record_app` plays a script in the open BidHero window and saves it as an animated **WebP**. The app captures its own web view, so macOS does **not** need the Screen Recording permission. While recording, requests go to a local mock server built from your collections, never to the real hosts unless you allow them (see [Live hosts](#live-hosts)).

For AI agents, [docs/recording.md](docs/recording.md) is a step-by-step guide with the error messages explained.

1. Open BidHero with a workspace and turn on **Settings > Allow recording** (off by default).
2. Call the `record_app` MCP tool, or run the same thing from a shell without an MCP client:

```bash
bid-hero-mcp record script.json --out demo.webp
```

```json
{
  "steps": [
    { "action": "open_request", "file": "users.http", "index": 0 },
    { "action": "send" },
    { "action": "select_tab", "tab": "response_headers" },
    { "action": "wait", "ms": 800 }
  ]
}
```

| Action | Fields |
|---|---|
| `open_request` | `file` (relative to the workspace), `index` (default 0) |
| `set_url` / `set_body` | `url` / `body` (shown and sent, never saved) |
| `select_tab` | `tab`: `params`, `auth`, `headers`, `body`, `vars`, `tests`, `response_body`, `response_headers`, `response_tests`, `request_preview` |
| `send` | sends the open request and waits for the response |
| `run_collection` | `file` |
| `set_theme` | `theme`: `dark`, `midnight`, `light` |
| `wait` | `ms` |

- Without `--out` / `output_path` the file goes to Downloads. Existing files are never overwritten. BidHero asks for access to the folder before it starts, if macOS requires it.
- The open workspace is read from disk again first. A top-level `"workspace": "/absolute/path"` records another folder instead, once you agree in a dialog.
- Limits: 60 seconds, 100 steps, 1-15 fps (default 8).
- If a step fails, the recording stops, the part so far is saved, and the report has `"completed": false`.
- Your mouse and keyboard are ignored in the window while it records, and it returns to its previous state afterwards.
- The title bar, system dialogs, and the mouse pointer are not captured. Whatever is on screen is, so check the file before sharing it.
- WebSocket, SSE, MQTT, and gRPC requests and OAuth2 token fetches are refused while recording.
- Redirects are not followed; the 3xx response is shown instead.
- Values from `http-client.private.env.json` show only their last 4 characters while recording (`••••7d1e`). The request still sends the real value.

#### Live hosts

To show what a real server answers, list its host in the script and turn on **Settings > Allow live requests while recording** (off by default, separate from **Allow recording**):

```json
{
  "live_hosts": ["api.example.com"],
  "steps": [{ "action": "open_request", "file": "users.http", "index": 0 }, { "action": "send" }]
}
```

Requests to exactly those hosts are really sent, so a `POST` or `DELETE` changes real data; all others still go to the mock. Use plain host names: no scheme, port, path, or wildcard. The report lists `live_hosts`, which is empty when everything was mocked.

---

## CI / Cross-Platform Releases

GitHub Actions ([`.github/workflows/build-dmg.yml`](.github/workflows/build-dmg.yml)) runs the tests for every pull request and push to `main`, and builds the installers when you run it by hand:

- **macOS (`macos-latest`)**: `.dmg`
- **Windows (`windows-latest`)**: `.msi`, `.exe` (NSIS)
- **Linux (`ubuntu-22.04`)**: `.deb`

To release, open **Actions > CI & Release Builds > Run workflow** on `main`. Nobody types a version: `auto` reads the commits since the last tag and raises the major version for `type!:`, the minor for `feat:`, and otherwise the patch. The workflow downloads the crates once for all platforms and builds the installers, whose names have the version. Only when all of them are built does it commit the version to `Cargo.toml`, the only place that has it, move **Unreleased** in the changelog under it, tag, and create the GitHub Release. A failed or cancelled run changes nothing. Choose `none` to build installers only. `node scripts/release.mjs` does the file changes on your computer.

[`compile-crates.yml`](.github/workflows/compile-crates.yml) compiles the crates for each platform when dependencies change on `main`, and twice a week for new Rust versions. A release then only compiles BidHero itself. After changing dependencies, wait for that workflow before you release, or the release compiles the changed crates too.

### Website

The [website](https://thanhngochoang.github.io/bid-hero/) is the static page in [`site/`](site/). [`pages.yml`](.github/workflows/pages.yml) publishes it to GitHub Pages when `site/` changes on `main`.

---

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
