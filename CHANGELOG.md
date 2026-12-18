# Changelog

All notable changes to **BidHero** are documented in this file.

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
