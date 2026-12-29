// Every control needs a code, or an agent cannot use it. Run with `npm test`.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const src = join(import.meta.dirname, "..");
const files = readdirSync(src, { recursive: true, encoding: "utf8" })
  .filter((f) => f.endsWith(".ts") && !f.endsWith(".test.ts"))
  .map((f) => ({ name: f, text: readFileSync(join(src, f), "utf8") }));
files.push({ name: "index.html", text: readFileSync(join(src, "../index.html"), "utf8") });

const TAG = /<(?:button|input|select|textarea)\s(?:=>|[^>])*>/g;

test("every control in a template has a code", () => {
  const missing = files.flatMap(({ name, text }) =>
    (text.match(TAG) ?? []).filter((tag) => !tag.includes("data-code=")).map((tag) => `${name}: ${tag}`)
  );
  assert.deepEqual(missing, []);
});

test("every control built in code gets a code", () => {
  const missing = files.flatMap(({ name, text }) =>
    [...text.matchAll(/const (\w+) = document\.createElement\("(?:button|input|select|textarea)"\)/g)]
      .filter((m) => !text.slice(m.index, m.index + 900).includes(`${m[1]}.dataset.code =`))
      .map((m) => `${name}: ${m[1]}`)
  );
  assert.deepEqual(missing, []);
});

test("codes are unique and well formed", () => {
  const codes = files.flatMap(({ text }) => [...text.matchAll(/data-code="([^"$]+)"/g)].map((m) => m[1]));
  assert.ok(codes.length > 100, `only ${codes.length} codes found`);
  assert.deepEqual(codes.filter((c, i) => codes.indexOf(c) !== i), []);
  assert.deepEqual(codes.filter((c) => !/^[a-z-]+(\.[a-z0-9-]+)+(:\S+)?$/.test(c)), []);
});
