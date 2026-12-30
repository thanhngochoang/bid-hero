import assert from "node:assert/strict";
import { test } from "node:test";
import { withAnonymous } from "./anonymous.ts";

const shop = { name: "shop", path: "/work/shop" };

test("Anonymous is always offered, after the user's own workspaces", () => {
  assert.deepEqual(withAnonymous([], "/app/anonymous").map((w) => w.name), ["Anonymous"]);
  const list = withAnonymous([shop], "/app/anonymous");
  assert.deepEqual(list.map((w) => w.path), ["/work/shop", "/app/anonymous"]);
  // It lives in the app's own folder, which Git must never pick up.
  assert.equal(list[1].local_only, true);
});

test("Anonymous is never listed twice, and is left out if its folder could not be made", () => {
  const list = withAnonymous([shop], "/app/anonymous");
  assert.deepEqual(withAnonymous(list, "/app/anonymous"), list);
  assert.deepEqual(withAnonymous([shop], null), [shop]);
});
