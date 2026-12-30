import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { levelOf, raise, releaseNotes, setLockVersion, setVersion, versionIn } from "./release.mjs";

test("commits decide how far the version goes up", () => {
  assert.equal(levelOf(["fix: a", "docs: feat: b"]), "patch");
  assert.equal(levelOf(["fix: a", "feat(mcp): b"]), "minor");
  assert.equal(levelOf(["feat: a", "fix(core)!: b"]), "major");
  assert.equal(levelOf(["fix: a\n\nBREAKING CHANGE: b"]), "major");
  assert.deepEqual(["patch", "minor", "major"].map((l) => raise("1.9.3", l)), ["1.9.4", "1.10.0", "2.0.0"]);
  assert.throws(() => raise("1.0.0", "huge"), /huge/);
});

test("the version is written once, and in the lock file only for our packages", () => {
  const toml = readFileSync("Cargo.toml", "utf8");
  assert.equal(versionIn(setVersion(toml, "9.8.7")), "9.8.7");
  const lock = readFileSync("Cargo.lock", "utf8");
  const changed = setLockVersion(lock, "9.8.7").split("\n").filter((line, i) => line !== lock.split("\n")[i]);
  assert.deepEqual(changed, Array(3).fill('version = "9.8.7"'));
});

test("unreleased notes move under the new version", () => {
  const { notes, text } = releaseNotes("# Log\n\n## [Unreleased]\n\n- New\n\n## [1.0.0] - x\n\n- Old\n", "1.1.0", "2027-01-02");
  assert.equal(notes, "- New");
  assert.equal(text, "# Log\n\n## [Unreleased]\n\n## [1.1.0] - 2027-01-02\n\n- New\n\n## [1.0.0] - x\n\n- Old\n");
  assert.throws(() => releaseNotes(text, "1.2.0", "x"), /nothing under/);
});
