// Unit tests for the original's remote pictures (card ux-134, D115). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { KnownPictures, originalAddress } from "../src/originalPictures.ts";

test("only an https address with a host is an original picture's address, kept as written", () => {
  const kept = "https://img.example.test/a b.png?x=1&y=2";
  assert.equal(originalAddress(kept), kept);
  for (const bad of [null, "", "http://img.example.test/a.png", "//img.example.test/a.png", "javascript:alert(1)", "data:image/png;base64,AA", "https://", " https://x.test/", "a.png"]) {
    assert.equal(originalAddress(bad), null, String(bad));
  }
});

test("a paste may bring only addresses this editor held", () => {
  const known = new KnownPictures();
  known.add("https://img.example.test/a.png");
  known.add(null);
  assert.equal(known.has("https://img.example.test/a.png"), true);
  assert.equal(known.has("https://img.example.test/b.png"), false);
  assert.equal(known.has(null), false);
});
