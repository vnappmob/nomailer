import assert from "node:assert/strict";
import test from "node:test";
import { quotaAdvice } from "../src/lib/quota.ts";

test("there is advice only when the mailbox is nearly full or full", () => {
  assert.equal(quotaAdvice({ level: "ok" }), null);
  assert.match(quotaAdvice({ level: "near" }), /almost full/);
  assert.match(quotaAdvice({ level: "full" }), /is full/);
  assert.match(quotaAdvice({ level: "full" }), /Deleted Items/);
});

import { isLimited, quotaLineHelp, quotaStatusText } from "../src/lib/quota.ts";

const LIMITED = { used: 1, limit: 10, percent: 10, level: "ok" };

test("a server without a limit is told apart from one that reports nothing (card p5-11)", () => {
  assert.equal(isLimited(LIMITED), true);
  assert.equal(isLimited({ unlimited: true }), false);
  assert.equal(quotaStatusText({ unlimited: true }), "No limit set on the server");
  assert.equal(quotaStatusText(undefined), "Not reported by the server");
  assert.equal(quotaLineHelp({ unlimited: true }), "This mailbox has no limit on the server.");
  assert.equal(quotaLineHelp(undefined), "The server does not report mailbox space.");
  assert.equal(quotaLineHelp(LIMITED), null);
});
