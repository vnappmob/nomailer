// Guard for decisions D36 and D37: no frame in the UI may run script. A
// message frame may carry `allow-same-origin` only because `allow-scripts`
// is never beside it. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const root = new URL("../src", import.meta.url).pathname;

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : /\.(svelte|ts)$/.test(e.name) ? [join(dir, e.name)] : [],
  );
}

test("no frame in the UI allows scripts", () => {
  const offenders = files(root).filter((f) => /allow-scripts/.test(readFileSync(f, "utf8").replace(/<!--[\s\S]*?-->|\/\/.*$/gm, "")));
  assert.deepEqual(offenders, []);
});

test("the reader and the conversation frames are sandboxed with allow-same-origin only", () => {
  for (const name of ["lib/Reader.svelte", "lib/Thread.svelte", "lib/PrintView.svelte"]) {
    const text = readFileSync(join(root, name), "utf8");
    const sandboxes = [...text.matchAll(/<iframe[\s\S]*?sandbox="([^"]*)"/g)].map((m) => m[1]);
    assert.deepEqual(sandboxes, ["allow-same-origin"], name);
  }
});
