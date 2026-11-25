// Unit tests for the rule summary in Settings; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { ruleSummary } from "../src/settings/summary.ts";

const base = { name: "r", enabled: true, conditions: [], markRead: false, flag: false, action: "keep", folder: "", stop: false };

test("a rule without conditions or actions applies to every message", () => {
  assert.equal(ruleSummary(base), "Every message");
});

test("conditions and actions read like the editor", () => {
  const rule = {
    ...base,
    conditions: [{ kind: "from", text: "billing@example.test" }, { kind: "attachment", text: "" }],
    action: "move",
    folder: "Vendors",
    flag: true,
    stop: true,
  };
  assert.equal(
    ruleSummary(rule),
    'Sender contains "billing@example.test", Has an attachment · move to Vendors, flag, stop processing more rules',
  );
});

test("delete and mark as read", () => {
  assert.equal(
    ruleSummary({ ...base, conditions: [{ kind: "subject", text: "x" }], action: "delete", markRead: true }),
    'Subject contains "x" · delete, mark as read',
  );
});
