// Unit tests for the message window's helpers (card p4-20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { emailIdFromSearch, messageWindowTitle } from "../src/lib/messageWindow.ts";

test("the message comes from the address, and only a plain positive number counts", () => {
  assert.equal(emailIdFromSearch("?window=message&email=42"), 42);
  assert.equal(emailIdFromSearch("?email=7&window=message"), 7);
  for (const bad of ["", "?window=message", "?email=", "?email=0", "?email=-3", "?email=1.5", "?email=abc", "?email=1e3", "?email=1234567890123456"]) {
    assert.equal(emailIdFromSearch(bad), null, bad);
  }
});

test("the title is the subject, or says there is none", () => {
  assert.equal(messageWindowTitle("Quarterly plan"), "Quarterly plan");
  assert.equal(messageWindowTitle("  "), "(no subject)");
  assert.equal(messageWindowTitle(null), "(no subject)");
});
