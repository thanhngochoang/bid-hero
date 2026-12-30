import assert from "node:assert/strict";
import { test } from "node:test";
import { startingPlace } from "./lastPlace.ts";

const paths = ["/work/a", "/work/b"];
const saved = (place: unknown) => JSON.stringify(place);

test("starts in the workspace and request that were open last", () => {
  const place = { workspace: "/work/b", file: "users.http", index: 2 };
  assert.deepEqual(startingPlace(saved(place), paths), place);
});

test("starts in the first workspace when nothing usable was saved", () => {
  const first = { workspace: "/work/a", file: null, index: 0 };
  for (const raw of [null, "", "not json", "null", "[]", saved({ workspace: "/work/closed", file: "x.http", index: 1 })]) {
    assert.deepEqual(startingPlace(raw, paths), first, String(raw));
  }
});

test("ignores a damaged request but keeps the workspace", () => {
  assert.deepEqual(startingPlace(saved({ workspace: "/work/b", file: 5, index: -1 }), paths), {
    workspace: "/work/b", file: null, index: 0,
  });
});

test("has no place without workspaces", () => {
  assert.equal(startingPlace(null, []), null);
});
