import assert from "node:assert/strict";
import test from "node:test";
import { quotaAdvice } from "../src/lib/quota.ts";

test("there is advice only when the mailbox is nearly full or full", () => {
  assert.equal(quotaAdvice({ level: "ok" }), null);
  assert.match(quotaAdvice({ level: "near" }), /almost full/);
  assert.match(quotaAdvice({ level: "full" }), /is full/);
  assert.match(quotaAdvice({ level: "full" }), /Deleted Items/);
});
