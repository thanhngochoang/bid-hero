# Changelog

All notable changes to **BidHero** are documented in this file.

## [Unreleased]

## [1.1.0] - 2026-12-30

### Added
- **Load Test**: `bid-hero-mcp load`, or the `load_test` MCP tool, runs a `.http` file with many virtual users at once and reports requests per second, response times, and failures. `> {% %}` scripts run as in the Collection Runner, outside the measured times. Settings can be `# @load` lines in the file, and `--max-p95` and `--max-errors` decide the exit code. Only this computer can be tested until you allow a host. See [docs/load-test.md](docs/load-test.md).
- **Load Test in the App**: Right-click a collection or a request and choose **Load Test** to run it with live charts of requests per second and p95, numbers for each request, and PASS or FAIL at the end. A system dialog asks before any server other than this computer is tested.
- **Command Line Without MCP**: Every MCP tool is now also a `bid-hero-mcp` command: `workspaces`, `list`, `show`, `envs`, `run`, `draft`, `import-curl`, and `import-openapi`, next to `record`, `snapshot`, and `ui`. See [docs/cli.md](docs/cli.md).
- **Agent Control (macOS)**: Every button and field has a short code such as `req.send`. `bid-hero-mcp snapshot` and `bid-hero-mcp ui`, or the `ui_snapshot` and `ui_action` MCP tools, take a picture of the open window, list its controls and layout problems, and use them. Off by default; turn it on in **Settings > Allow agent control**. Deleting, closing workspaces, Git changes, and saving Settings stay with the user. Recording scripts can use the codes with `click`, `menu`, and `type`.
- **Record the App (macOS)**: The new `record_app` MCP tool, and `bid-hero-mcp record script.json` without an MCP client, play a script in the open BidHero window against a local mock server and save it as an animated WebP. The app captures its own web view, so the Screen Recording permission is not needed. Off by default; turn it on in **Settings > Allow recording**.
- **Live Hosts While Recording**: A recording script can list `live_hosts` whose requests are really sent; all others still go to the mock server. Needs the new **Settings > Allow live requests while recording**, off by default. The report returns `live_hosts`.
- **Secrets Masked While Recording**: Values from `http-client.private.env.json` show only their last 4 characters in the recorded window. The request keeps the real value.
- **Work Without a Workspace**: Pick **Anonymous** in the workspace list, or just start: a new installation opens it. Its requests are saved in the app's own folder, not in a project. It cannot be closed and stays out of Git.
- **Start Where You Left Off**: BidHero opens the workspace and request that were open last, instead of the first workspace on the list.
- **Reload Workspace**: ↻ next to the workspace list reads collections and environments from disk again. Unsaved changes stay.
- **Record Another Workspace**: A top-level `workspace` in a recording script opens that folder for one recording, after you agree in a dialog. The previous workspace comes back afterwards.
- **Close a Request**: ✕ next to Save closes the open request and keeps its file. Deleting the open request or its collection now closes it too, instead of leaving it on screen.
- **Close a Workspace**: ✕ beside a workspace in the dropdown takes it off the list. The folder and its files stay on disk.
- **Unsaved Changes**: BidHero asks before closing or switching away from a request with unsaved changes. They used to be dropped silently.
- **JetBrains Response Handlers**: `> {% ... %}` scripts now run in an embedded JavaScript engine (Boa) with `client.test`, `client.assert`, `client.log`, `client.global.set/get`, and `response.status/body/headers/contentType`. Test results appear in the Tests panel, and values from `client.global.set` carry over to later requests in the session and in the Collection Runner. The script can be edited in the request's **Tests** tab.
- **Per-Folder Environments**: `http-client.env.json` / `http-client.private.env.json` next to a `.http` file in a sub-folder are loaded and override the workspace-root ones, as in JetBrains.
- **Integration Tests**: `crates/core/tests/` covers the JetBrains-compatible parser, response handlers, and an end-to-end Collection Runner run against a local stub server.

### Security
- **Text from Files, Servers, and Git Is Never Markup**: A request name, a file name, a branch or author name, or a response header could hold HTML that ran as code in the app, with access to your files. All of it is now shown as plain text, and a content security policy blocks inline scripts.
- **File Access Is Limited to Your Folders**: The app's window can read, write, and delete only collection files in your workspaces and the drafts folder, never in hidden folders such as `.git`. New workspaces, imports, and exports need a path you chose in a system dialog.
- **Opening a Folder Runs Nothing From It**: `git status` and `git log` ignore file system monitors, hooks, filters, and signature programs that the folder's own Git configuration names. Pull, commit, and push still run hooks and filters, as in a terminal.
- **Settings Ask Before They Allow More**: Turning on recording, live requests, or agent control, or typing a new drafts folder, asks in a system dialog. Commands left to the user are now also refused outside the page while an agent or a script uses the app.
- **MCP and CLI Write Only in the Workspace**: `import_curl` and `create_draft` refuse paths outside the workspace, and `target_collection` must be a `.http` file. A server started with `--workspace` no longer accepts a `workspace_path` outside that folder.
- **PKCE Login on Windows**: The login address was passed through `cmd`, which ran whatever followed a `&`. Only `http` and `https` addresses are opened now, without a shell.
- **SSE and gRPC Keep Your Secrets**: Client secrets, passwords, and AWS keys from a request's auth settings were sent to the server as headers. They now stay on this computer. SSE signs in with OAuth2 or AWS SigV4, and gRPC with OAuth2.
- **MCP Reads and Uploads Only Your Collections**: The MCP tools open only `.http`, `.http.tmp`, and `.bru` files in the workspace or the drafts folder, so not `http-client.private.env.json`. Requests they send can upload only files in the workspace that are not made for secrets. Shell commands can still name any file.
- **Load Tests Log In Only at Allowed Hosts**: The OAuth2 token URL needs the same permission as the tested host, and a redirect cannot take the client secret elsewhere.
- **No Login While Recording**: Writing the OAuth2 token header twice got around the block on fetching tokens.

### Fixed
- `{{$uuid}}`, `{{$guid}}`, and `{{$randomInt}}` could give the same value to requests sent at the same time.
- When macOS did not let BidHero save in a folder, the recording was lost at the end. BidHero now checks first: macOS asks for access, and if that was refused before, a folder dialog gives access without a trip to System Settings.
- A recording did not show `.http` files and environment values added since the workspace was opened.
- A workspace folder that could not be read looked like an empty one. BidHero now shows the reason.
- The `import_curl` MCP tool replaced a collection it could not read as text, and ignored the drafts folder chosen in Settings.
- `--read-only` and `BIDHERO_READ_ONLY` had no effect on the `record` and `ui` commands.
- **+ New Collection**, **+ New Env**, and **Add to Collection** (cURL import) did nothing in the macOS app. They now ask for the name in a dialog.
- Saving or moving a request to a new collection whose name was already taken overwrote that collection. BidHero now refuses the name.
- `⌘/Ctrl + N` did nothing without a workspace, and two quick presses overwrote the first new request. It now also puts the cursor in the URL bar.
- The mock server answered 404 for routes with a variable in the path (`/users/{{id}}`) when called with a real value.
- Response handler scripts were sent to the server as part of the request body (GET with a body, invalid JSON on POST).
- Request lines with spaces in the URL (`?filter=userName eq "x"`) were cut at the first space, and a trailing `HTTP/1.1` was taken as the URL.
- Saving a `.http` file dropped its comments and response handlers.

## [1.0.1] - 2026-12-18

### Changed
- **Web Components Architecture**: Split `index.html` into zero-dependency native Light DOM Web Components (`<bh-header>`, `<bh-sidebar>`, `<bh-request-pane>`, `<bh-response-pane>`, `<bh-modals>`).
- **Linux Release**: Build only `.deb` on Linux and drop the heavy `.AppImage` bundle.

## [1.0.0] - 2026-12-18

### Added
- **Inherit Auth from Collection**: Configure collection-level authentication (`# @collection-auth <Header>: <Value>`) and inherit it per request (`# @auth inherit`) across Bearer, Basic, API Key, OAuth 2.0, Digest, and AWS SigV4.
- **Unified `Dropdown` Component**: Shared custom dropdown (`src/components/Dropdown.ts`) across Workspace, Environment (`-- No Env --`), Import, More Tools, and Save split-button menus.
- **Save Request to Collection Modal & Clickable Breadcrumb**: Smooth workflow for saving unassigned requests or moving requests/drafts into existing or newly created collections.

### Fixed & Improved
- Restored `.btn.btn-send` orange primary styling in Light theme and adapted the BidHero SVG logo (`B` fill and lightning cutout stroke) to the active theme.
- Fixed custom `drafts_dir` path resolution across read, save, and delete operations.
- Unified form control `font-family` inheritance and upright `-- No Env --` empty state styling.

## [0.1.0] - 2026-12-18

### Added
- **Multi-Protocol API Client**: Support for `GET`, `QUERY`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`, **WebSocket (`WS`)**, **SSE**, **gRPC**, and **MQTT** powered by Rust (`reqwest`, `tokio-tungstenite`, `rumqttc`).
- **Postman / Bruno-Style Visual Builder**:
  - Separated Method + URL bar with color-coded method pills.
  - Dedicated tabs for **Params** (bidirectional URL query sync), **Auth** (`Bearer Token`, `Basic Auth`, `API Key`, `OAuth 2.0`, `Digest Auth`, `AWS SigV4`), **Headers**, **Body** (`JSON`, `form-data` with file uploads, `x-www-form-urlencoded`, `GraphQL`, `raw`), **Tests**, and **Variables** (`@var`).
  - `{{variable}}` autocomplete with live URL and full HTTP request preview.
- **Native `.http` Storage & Local Drafts**:
  - Two-way `.http` parser/writer (`###` blocks, `@var = value`, `http-client.env.json`, `http-client.private.env.json`).
  - Local scratchpad drafts (`*.http.tmp`), automatically gitignored or stored in a custom Drafts directory.
  - **Local-Only Mode** to use a project folder without tracking `.http` files in Git.
- **Collections, Variants, Import & Export**:
  - Collapsible collections, Request Variants, Drag & Drop, and Right-Click Context Menu (`View Raw .http`, duplicate, move, export).
  - **cURL** command import, **OpenAPI** import & auto-generated docs, and **`.bid`** zip bundle export/import.
- **Automation & Testing**:
  - **Collection Runner** with sequential execution and assertion reports.
  - Built-in **Mock Server** for offline API development.
- **Git Sync & Conflict Resolver**:
  - Unified Git status pill (branch, author + avatar, ahead/behind, changed files) with Pull / Commit & Push.
  - Built-in Conflict Resolver (`Mine`, `Theirs`, `Keep Both`, `Abort Merge`).
- **Ergonomic UI & Themes**:
  - Single-row adaptive header with Workspace & Environment split buttons, Dark / Midnight Blue / Light themes, keyboard shortcuts, and collapsible drag-resizable sidebars.
- **Cross-Platform CI & License**:
  - GitHub Actions workflow ([`.github/workflows/build-dmg.yml`](.github/workflows/build-dmg.yml)) building macOS (`.dmg`), Windows (`.msi`, `.exe`), and Linux (`.deb`, `.AppImage`).
  - Licensed under **Apache-2.0** ([LICENSE](LICENSE)).

### Fixed
- Removed duplicate nested Tauri commands in `src-tauri/src/lib.rs` (`run_collection`, `start_mock`, `stop_mock`, `get_mock_status`).
- Normalized Windows relative paths in `crates/core/src/workspace.rs` and corrected Cargo workspace bundle artifact paths in CI.
