import assert from "node:assert/strict";
import { test } from "node:test";
import { collectionFile } from "./collectionName.ts";

test("turns a name into a .http path inside the workspace", () => {
  assert.equal(collectionFile("orders"), "orders.http");
  assert.equal(collectionFile("  auth/tokens "), "auth/tokens.http");
  assert.equal(collectionFile("users.http"), "users.http");
  assert.equal(collectionFile("v1..2"), "v1..2.http");
});

test("refuses names that are empty or lead outside the workspace", () => {
  for (const name of ["", "  ", "../other", "a/../../b", "..\\b", "/etc/x", "C:\\x", "a//b", "a/", ".http"]) {
    assert.throws(() => collectionFile(name), Error, name);
  }
});
