// Unit tests for the address check of the composer's link dialog (card ux-94, D93).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { linkAddress } from "../src/lib/linkDialog.ts";

test("an address without a scheme gets https://", () => {
  assert.equal(linkAddress("portal.example.test/prices"), "https://portal.example.test/prices");
  assert.equal(linkAddress("  example.test  "), "https://example.test");
});

test("web and mail addresses are kept as they are", () => {
  assert.equal(linkAddress("http://example.test/a?b=c"), "http://example.test/a?b=c");
  assert.equal(linkAddress("HTTPS://Example.test"), "HTTPS://Example.test");
  assert.equal(linkAddress("mailto:lan@example.test"), "mailto:lan@example.test");
});

test("other schemes, spaces and empty input are refused", () => {
  for (const bad of ["", "   ", "ftp://files.example.test", "javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "https://", "two words.test", "mailto:nobody"]) {
    assert.equal(linkAddress(bad), null, bad);
  }
});
