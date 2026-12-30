# Seeing and using BidHero: guide for AI agents

Take a picture of the open BidHero window, check its layout, and use its buttons by code. macOS only. No Screen Recording permission is needed. To make a video instead, see [recording.md](recording.md).

## Before you start

1. BidHero is open.
2. **Settings > Allow agent control** is on. It is off by default and separate from **Allow recording**. Ask the user to turn it on; do not edit the settings file for them.
3. You have the `bid-hero-mcp` binary, built with `cargo build --release -p bid-hero-mcp`, or it is registered as an MCP server.

**This is the user's real app, not a mock.** `req.send` sends a real request with real credentials, and `req.save` writes the file. Ask the user before sending a request that changes data.

## See the window

```bash
bid-hero-mcp snapshot --out ui.png --labels
```

`--labels` draws each control's code on the picture. Leave it out to judge how the window really looks. `bid-hero-mcp ui list` prints the same report without a picture. As MCP tools: `ui_snapshot` with `labels`, or with `"image": false` for the list only.

The report has one line per control:

```json
{"code":"req.send","kind":"button","label":"Send","x":918,"y":136,"w":106,"h":46}
```

| Field | Meaning |
|---|---|
| `x`, `y`, `w`, `h` | Box in pixels of the picture (in page pixels for `ui list`) |
| `value` | Content of a field |
| `on` | Pressed, checked, selected, or expanded |
| `disabled` | Cannot be used now |
| `hidden` | Why it cannot be clicked now, such as `behind an open dialog or menu` |
| `user_only` | Why only the user may use it |

## Use a control

```bash
bid-hero-mcp ui click tab.headers
bid-hero-mcp ui type req.url "https://api.example.com/users"
bid-hero-mcp ui menu "tree.open:users.http#0"
bid-hero-mcp ui click menu.duplicate
```

`type` replaces the text of a field, or picks an option of a list by value or label. `menu` opens the right-click menu. As an MCP tool: `ui_action` with `action`, `code`, and `text`.

Each command waits until the app is done, for example until the response has arrived. It returns the open `dialog` with its `message` and `problem` (such as a name that is taken), the `toast`, the `response` status, and `errors`. The exit code is 0 (done), 1 (failed), or 2 (wrong arguments).

Codes stay the same between runs, so they can be used in scripts. Only controls on screen can be used: open the menu or dialog first. Items in a list carry their name, such as `ws.open:shop-api` or `env.select:dev`. When two have the same code, the second one is `...~2`.

## Check the layout

`issues` lists what the app found itself:

| Kind | Meaning |
|---|---|
| `covered` | Something sits on top of the control |
| `cut-off`, `off-screen` | Part or all of the control is outside the visible area |
| `text-overflow`, `text-cut` | Text is wider than its box |
| `page-overflow` | The whole page is too wide |
| `no-code` | A control without a code: a bug in BidHero |

`"problem": false` marks text shortened with "…" on purpose. An empty list does not mean the window looks right: colors, alignment, and wording need a look at the picture.

## Left to the user

Deleting, closing a workspace, Git pull, push, and conflict actions, saving Settings (which also asks in a system dialog before it allows more), browser sign-in, and anything that opens a system file dialog. `ask.discard` works only when every unsaved change was made by you. Ask the user to do these; do not look for another way.

Values from `http-client.private.env.json` show only their last 4 characters. Secrets typed into a `.http` file, and tokens a server returns, are **not** masked.

## Errors

| Message | What to do |
|---|---|
| `Cannot reach BidHero (No such file ...)` or `(Connection refused ...)` | Open the app and have the user turn on Allow agent control |
| `Cannot reach BidHero (Operation not permitted ...)` | Your shell's sandbox blocks the local socket. Run this command outside the sandbox, with the user's approval |
| `Turn on Settings > Allow agent control` | Ask the user |
| `BidHero is busy with ...` | Wait for the recording or the other action |
| `No control '...' on screen` | Take a new snapshot; the message lists similar codes |
| `'...' cannot be used: ...` | Close the dialog or menu in front of it |
| `'...' is off limits: ...` | Ask the user to do it |
