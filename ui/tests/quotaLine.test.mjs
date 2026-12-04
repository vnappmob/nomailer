// Unit tests for the colours, tooltip and accessible name of the folder
// pane's mailbox space line (card ux-71). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { quotaAccessibleName, quotaTone, quotaTooltip } from "../src/lib/quota.ts";

const limit = 1000;
const at = (used) => ({ used, limit, percent: Math.min(100, Math.floor((used * 100) / limit)), level: "ok" });
const size = (b) => `${b} B`;

test("normal up to and including 80 percent, orange above it", () => {
  assert.equal(quotaTone(at(0)), "ok");
  assert.equal(quotaTone(at(800)), "ok");
  assert.equal(quotaTone(at(801)), "warn");
  assert.equal(quotaTone(at(900)), "warn");
});

test("red above 99 percent, orange up to and including it", () => {
  assert.equal(quotaTone(at(990)), "warn");
  assert.equal(quotaTone(at(991)), "over");
  assert.equal(quotaTone(at(1000)), "over");
  assert.equal(quotaTone(at(1200)), "over");
});

test("the ratio comes from the bytes, not from the rounded percent", () => {
  // 80.5 percent shows as 80, and is already orange.
  assert.equal(at(805).percent, 80);
  assert.equal(quotaTone(at(805)), "warn");
});

test("a missing limit is never a warning", () => {
  assert.equal(quotaTone({ used: 5, limit: 0 }), "ok");
});


test("the tooltip reads percent, used and limit", () => {
  assert.equal(quotaTooltip({ used: 740, limit: 1000, percent: 74, level: "ok" }, size), "74% used · 740 B of 1000 B");
});

test("the accessible name carries the warning in words and no label text is added to the line", () => {
  assert.equal(quotaAccessibleName(at(740), size), "Mailbox space: 74% used · 740 B of 1000 B. Opens account details.");
  assert.match(quotaAccessibleName(at(850), size), /, almost full\. Opens account details\.$/);
  assert.match(quotaAccessibleName(at(1000), size), /, full\. Opens account details\.$/);
});

test("the ring levels: normal, warning above 80, full above 99, none without a limit (card ux-79)", () => {
  assert.equal(quotaTone(at(740)), "ok");
  assert.equal(quotaTone(at(970)), "warn");
  assert.equal(quotaTone(at(1000)), "over");
  assert.equal(quotaTone({ used: 0, limit: 0 }), "ok");
});
