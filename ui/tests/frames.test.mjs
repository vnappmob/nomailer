// Guard for decisions D36 and D37: no frame in the UI may run script. A
// message frame may carry `allow-same-origin` only because `allow-scripts`
// is never beside it. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { messageSandbox } from "../src/lib/messageSandbox.ts";

const root = new URL("../src", import.meta.url).pathname;

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : /\.(svelte|ts)$/.test(e.name) ? [join(dir, e.name)] : [],
  );
}

test("no frame in the UI allows scripts", () => {
  const offenders = files(root).filter((f) => /allow-scripts/.test(readFileSync(f, "utf8").replace(/<!--[\s\S]*?-->|\/\*[\s\S]*?\*\/|\/\/.*$/gm, "")));
  assert.deepEqual(offenders, []);
});

test("the message frames take their sandbox from one helper; other frames stay as they were", () => {
  const expected = {
    "lib/Reader.svelte": ["{messageSandbox(bridge)}"],
    "lib/Thread.svelte": ["{messageSandbox(bridge)}"],
    "lib/SelectionSummary.svelte": ["{messageSandbox(bridge)}"],
    "lib/PrintView.svelte": ['"allow-same-origin"'],
    "lib/Composer.svelte": ['""'],
  };
  for (const [name, sandboxes] of Object.entries(expected)) {
    const text = readFileSync(join(root, name), "utf8");
    const found = [...text.matchAll(/<iframe[\s\S]*?sandbox=("[^"]*"|\{[^}]*\})/g)].map((m) => m[1]);
    assert.deepEqual(found, sandboxes, name);
  }
});

test("the flag for email addresses is there in the desktop app on macOS only (D119)", () => {
  assert.equal(messageSandbox({ framesOpenMailAddresses: true }), "allow-same-origin allow-top-navigation-to-custom-protocols");
  assert.equal(messageSandbox({ framesOpenMailAddresses: false }), "allow-same-origin");
  const flag = (bridge) => /^ {2}framesOpenMailAddresses: (.*),$/m.exec(readFileSync(join(root, `bridge/${bridge}.ts`), "utf8"))?.[1];
  assert.equal(flag("native"), "/Mac/i.test(navigator.platform)");
  assert.equal(flag("web"), "false");
});
