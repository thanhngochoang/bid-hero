import assert from "node:assert/strict";
import { test } from "node:test";
import { refuseCall, refuseCode } from "./policy.ts";

const live = { recording: false, ownEdits: false };
const recording = { recording: true, ownEdits: false };

test("leaves destructive and permission controls to the user", () => {
  for (const code of [
    "tree.delete-draft:a.http.tmp", "menu.delete-request", "menu.delete-collection", "env.delete",
    "ws.close:shop", "ws.close:shop~2", "ask.close", "git.push", "git.pull", "git.abort", "git.resolve:ours:0",
    "settings.save", "settings.allow-agent", "settings.allow-recording", "settings.allow-live",
    "ws.add", "import.bid", "req-auth.authorize", "body-form.0.browse",
  ]) {
    assert.ok(refuseCode(code, live), code);
  }
});

test("allows ordinary work", () => {
  for (const code of ["req.send", "req.save", "tree.open:users.http#0", "ws.open:shop", "git.open", "params.0.delete"]) {
    assert.equal(refuseCode(code, live), null, code);
  }
});

test("lets the agent discard only its own edits", () => {
  assert.ok(refuseCode("ask.discard", live));
  assert.equal(refuseCode("ask.discard", { ...live, ownEdits: true }), null);
});

test("blocks the backend command too, whatever control led to it", () => {
  for (const cmd of ["delete_http_file", "git_commit_push", "remove_workspace", "save_settings", "pick_folder"]) {
    assert.ok(refuseCall(cmd, live), cmd);
  }
  assert.equal(refuseCall("save_http_file", live), null);
});

test("a recording can read and send, never write or switch workspace", () => {
  assert.equal(refuseCall("execute_http_request", recording), null);
  assert.equal(refuseCall("read_http_file", recording), null);
  for (const cmd of ["save_http_file", "save_draft", "save_env_file", "start_mock", "some_new_command"]) {
    assert.ok(refuseCall(cmd, recording), cmd);
  }
  assert.ok(refuseCode("ws.open:other", recording));
  // It could bring in private values that the recording does not know to mask.
  assert.ok(refuseCode("ws.reload", recording));
  assert.equal(refuseCode("ws.reload", live), null);
  assert.ok(refuseCode("load.start", recording));
  assert.ok(refuseCall("start_load_test", recording));
  assert.equal(refuseCode("load.start", live), null);
  assert.ok(refuseCode("settings.theme", recording));
  assert.equal(refuseCode("req.send", recording), null);
});
