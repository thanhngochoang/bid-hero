# BidHero

A lightweight, offline-first, cross-platform desktop API client built with **Rust** and **Tauri v2**. Designed as a fast, Git-friendly alternative to Postman and Bruno that stores all collections natively as standard **`.http`** files under the hood.

---

## Features

- **Postman / Bruno-Style Visual Builder**
  - Separated **Method + URL Bar** with color-coded methods (`GET`, `QUERY`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`, `WS`).
  - Dedicated tabs for **Params** (bidirectional URL query sync), **Auth** (Bearer Token, Basic Auth, API Key), **Headers**, **Body** (`JSON`, `form-data` with file uploads, `x-www-form-urlencoded`, `GraphQL`, `raw`), and **Collection Variables** (`@var`).
  - **Drag & Drop** and **Right-Click Context Menu** to move, duplicate, or inspect the underlying `.http` file (`View Raw .http`).
- **Standard `.http` Storage (Zero Cloud Lock-In)**
  - Two-way read/write for `.http` files (`###` request blocks, `@var = value`, `http-client.env.json`, `http-client.private.env.json`).
  - **Drafts (`*.http.tmp`)**: Scratchpad requests stay local and are automatically added to `.gitignore` (or stored in a custom Drafts folder configured in **Settings**).
- **Import `curl` → Request**
  - Paste any `curl` command (Chrome DevTools, Swagger, OpenAPI) to convert it into a structured request in **Drafts** or a **Collection**.
- **Variable Autocomplete & Live Preview**
  - Type `{{` in URL, Body, Params, Headers, or Auth fields to autocomplete variables from the active Environment and Collection with live value previews.
  - Hover over the URL bar to preview the resolved URL, or open the **Request** tab in the right panel to inspect the full resolved HTTP request.
- **Visual Environments & Themes**
  - Manage `Shared (Git)` and `Private (Local only)` environments via a visual Key-Value table.
  - Built-in **Dark**, **Midnight Blue**, and **Light** themes in **Settings**.
- **Multi-Workspace & Git Sync with Conflict Resolver**
  - Switch between multiple project folders.
  - View `git config` (`branch`, `user.name`, `user.email`, `remote`), per-request Git author + avatar + relative timestamp, and run **Pull / Commit & Push**.
  - Built-in **Conflict Resolver** (`Mine`, `Theirs`, `Keep Both`, `Abort Merge`) when `git pull` encounters conflicts in `.http` files.
- **Keyboard Shortcuts**
  - `⌘/Ctrl + ↵` Send · `⌘/Ctrl + S` Save · `⌘/Ctrl + N` New Draft · `⌘/Ctrl + I` Import cURL · `⌘/Ctrl + L` Focus URL · `⌘/Ctrl + K` Filter · `⌘/Ctrl + G` Git Sync · `⌘/Ctrl + E` Environments · `⌘/Ctrl + ,` Settings · `?` Shortcuts Help.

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

## Tech Stack

- **Core Engine**: Rust (`reqwest`, `tokio`, `tokio-tungstenite`, `serde`, `shell-words`)
- **Desktop Shell**: Tauri v2 (`rfd` native file/folder dialogs, macOS `NSApplication` icon)
- **Frontend**: TypeScript, Vite, CSS variables (Dark / Midnight / Light themes)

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
cargo test -p http-client-core
npm run tauri build
```

---

## CI / Cross-Platform Releases

GitHub Actions (`.github/workflows/build-dmg.yml`) automatically builds installers for all three desktop platforms on push to `main` / `master`, tag push (`v*`), or manual `workflow_dispatch`:

- **macOS (`macos-latest`)**: `.dmg`
- **Windows (`windows-latest`)**: `.msi`, `.exe` (NSIS)
- **Linux (`ubuntu-22.04`)**: `.deb`, `.AppImage`
