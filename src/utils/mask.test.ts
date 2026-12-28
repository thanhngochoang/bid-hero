// Run with `npm test` (Node 22.18+ runs TypeScript directly).
import assert from "node:assert/strict";
import { test } from "node:test";
import { createMasker } from "./mask.ts";

const TOKEN = "sk-live-8f3a9b2c7d1e";

test("shows only the last four characters", () => {
  const mask = createMasker([TOKEN]);
  assert.equal(mask(`Authorization: Bearer ${TOKEN}`), "Authorization: Bearer ••••7d1e");
  assert.equal(mask(`${TOKEN} and ${TOKEN}`), "••••7d1e and ••••7d1e");
  assert.equal(mask("nothing private here"), "nothing private here");
});

test("masks a value however the page or server encodes it", () => {
  const secret = 'p@ss "wörd"/+&\\end';
  const mask = createMasker([secret]);
  const shown = [
    secret,
    encodeURIComponent(secret),
    encodeURIComponent(secret).toLowerCase(),
    new URLSearchParams({ k: secret }).toString(),
    JSON.stringify({ k: secret }),
    JSON.stringify({ echoed: JSON.stringify({ k: secret }) }),
    JSON.stringify(secret).replace("ö", "\\u00F6").replace("/", "\\/"),
    secret.replace(/&/g, "&amp;").replace(/"/g, "&quot;"),
  ];
  for (const text of shown) {
    const masked = mask(text);
    assert.ok(masked.includes("••••\\end"), `${text} -> ${masked}`);
    assert.ok(!masked.includes("p@ss") && !masked.includes("p%40ss") && !/w(ö|%|\\)/.test(masked), masked);
  }
});

test("masks Basic credentials that contain a private value", () => {
  const mask = createMasker(["hunter2-long"]);
  assert.equal(mask(`Authorization: Basic ${btoa("lan:hunter2-long")}`), "Authorization: Basic ••••");
  const harmless = `Authorization: Basic ${btoa("lan:public")}`;
  assert.equal(mask(harmless), harmless);
});

test("hides values of four characters or fewer completely, as whole words only", () => {
  const mask = createMasker(["7", "1234"]);
  assert.equal(mask("id=7 pin: 1234"), "id=•••• pin: ••••");
  assert.equal(mask("port 17 and 12345"), "port 17 and 12345");
});

test("a value that contains another is masked as a whole", () => {
  const mask = createMasker(["secret", "secret-longer"]);
  assert.equal(mask("secret-longer secret"), "••••nger ••••cret");
});

test("masking twice changes nothing", () => {
  const mask = createMasker([TOKEN, "aaaaaaaa", "7"]);
  const once = mask(`${TOKEN} aaaaaaaa 7`);
  assert.equal(mask(once), once);
});

test("masks a multi-line value in a one-line field, which drops the line breaks", () => {
  const mask = createMasker(["-----KEY\nabc\r\nxyz9876"]);
  assert.equal(mask("-----KEYabcxyz9876"), "••••9876");
});

test("a value made of the mask character does not grow forever", () => {
  const mask = createMasker(["•"]);
  assert.equal(mask(mask("•")), mask("•"));
});

test("no private values means no masking", () => {
  assert.equal(createMasker([])("Bearer abc"), "Bearer abc");
});
