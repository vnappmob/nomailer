import { test } from "node:test";
import assert from "node:assert/strict";
import { safeImageSrc } from "../src/lib/safeImage.ts";

test("pictures the page holds are allowed", () => {
  assert.equal(safeImageSrc("data:image/png;base64,AAAA"), "data:image/png;base64,AAAA");
  assert.equal(safeImageSrc("DATA:IMAGE/JPEG;base64,AAAA"), "DATA:IMAGE/JPEG;base64,AAAA");
  assert.equal(safeImageSrc("blob:tauri://localhost/1234"), "blob:tauri://localhost/1234");
  assert.equal(safeImageSrc(" data:image/gif;base64,R0lG"), "data:image/gif;base64,R0lG");
});

test("remote and other sources are refused", () => {
  for (const src of [
    "https://tracker.example.test/p.png",
    "http://tracker.example.test/p.png",
    "//tracker.example.test/p.png",
    "data:text/html,<p>x</p>",
    "javascript:alert(1)",
    "file:///etc/hosts",
    "cid:logo@example.test",
    "/assets/logo.png",
    "",
    null,
    undefined,
  ]) {
    assert.equal(safeImageSrc(src), null, String(src));
  }
});
