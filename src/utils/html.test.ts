import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { html, raw } from "./html.ts";
import { avatarHtml } from "./format.ts";

const ATTACK = `"><img src=x onerror='alert(1)'>`;

test("escapes every value, in text and in attributes", () => {
  const out = String(html`<b title="${ATTACK}">${ATTACK}</b>`);
  assert.equal(out, `<b title="${ESCAPED}">${ESCAPED}</b>`);
});
const ESCAPED = "&quot;&gt;&lt;img src=x onerror=&#39;alert(1)&#39;&gt;";

test("nested templates and lists of them stay markup, plain strings do not", () => {
  const rows = ["a", "<b>"].map((v) => html`<i>${v}</i>`);
  assert.equal(String(html`<p>${rows}${"<u>"}${3}${null}${undefined}</p>`), "<p><i>a</i><i>&lt;b&gt;</i>&lt;u&gt;3</p>");
  assert.equal(String(html`${raw("<hr>")}`), "<hr>");
});

test("an avatar escapes the commit author and has no inline script", () => {
  const out = String(avatarHtml(ATTACK, `${ATTACK}@users.noreply.github.com`));
  assert.deepEqual(out.match(/<\w+/g), ["<span", "<img"]);
  assert.ok(!/\son\w+=["']/.test(out), out);
});

test("markup reaches the page only through setHtml", () => {
  const files = (readdirSync("src", { recursive: true }) as string[]).filter((f) => f.endsWith(".ts") && !f.endsWith(".test.ts"));
  const found = files.flatMap((file) =>
    readFileSync(`src/${file}`, "utf8")
      .split("\n")
      .filter((line) => /insertAdjacentHTML|document\.write|outerHTML\s*=|innerHTML\s*=(?!\s*"";)/.test(line))
      .map((line) => `${file}: ${line.trim()}`)
  );
  assert.deepEqual(found, ["utils/html.ts: el.innerHTML = String(markup);"]);
});
