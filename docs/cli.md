# BidHero from the command line: guide for AI agents

Everything the MCP server offers also works as a shell command, so no MCP client is needed. `workspaces`, `list`, `show`, `envs`, `run`, `load`, `draft`, and the imports work without the app being open.

## Install

```bash
cargo install --path crates/mcp
```

This puts `bid-hero-mcp` in `~/.cargo/bin`. `bid-hero-mcp --help` lists all commands.

To let an agent know about it, add this to your project's `CLAUDE.md` or `AGENTS.md`:

```markdown
Use the `bid-hero-mcp` command to read and run the `.http` files in this project. Run `bid-hero-mcp --help` first.
Ask me before running a request that changes data.
```

## Commands

Run them in the folder that holds the `.http` files, or add `--workspace <folder>`.

| Command | MCP tool |
|---|---|
| `workspaces` | `list_workspaces` |
| `list` | `list_collections` |
| `show users.http` | `read_collection` |
| `envs` | `list_environments` |
| `run users.http --index 0 --env dev` | `run_request` |
| `run - --env dev` (request on standard input) | `run_request` |
| `run users.http --all --env dev` | `run_collection` |
| `load users.http --users 50 --duration 60s` | `load_test`, see [load-test.md](load-test.md) |
| `draft idea request.http` | `create_draft` |
| `import-curl "curl https://..." --to users.http` | `import_curl` |
| `import-openapi openapi.yaml` | `import_openapi` |
| `record script.json --out demo.webp` | `record_app`, see [recording.md](recording.md) |
| `snapshot --out ui.png --labels`, `ui list` | `ui_snapshot`, see [agent-control.md](agent-control.md) |
| `ui click req.send`, `ui menu ...`, `ui type ...` | `ui_action`, see [agent-control.md](agent-control.md) |

- **`run` really sends the request**, with the real credentials of the environment. Ask the user before one that changes data.
- **`load` sends many requests at once.** Hosts other than this computer need `--allow-host`; ask the user first.
- Output is JSON on standard output, except `load`, which prints a table unless you add `--json`, and `import-curl` without `--draft` or `--to`, which prints the `.http` text. Errors go to standard error.
- Exit code: 0 done, 1 failed, 2 wrong usage. `run` returns 1 when a status is 400 or more or a test fails, and still prints the response.
- `draft` and `import-openapi` refuse to replace a file. `import-curl --to` adds to the end of the collection.
- `--read-only`, or `BIDHERO_READ_ONLY=1`, refuses `load` and commands that change files or use the app. `run` still sends requests.
