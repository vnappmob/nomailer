// Unit tests for the Create rule model; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { folderPath, formProblem, matchWording, ruleFromForm, suggestRule } from "../src/lib/createRule.ts";

const message = {
  from: [{ name: "Harbor Supplies Billing", email: "billing@harbor.example.test" }],
  to: [{ name: null, email: "minh@example.test" }],
  subject: "Invoice INV-2048 for November",
};
const folders = ["Inbox", "Inbox/Vendors", "Archive"];

test("sender and subject are suggested and on; the recipient is filled in but off", () => {
  const form = suggestRule(message, folders, "Inbox");
  assert.equal(form.name, "Harbor Supplies Billing");
  assert.deepEqual(form.from, { on: true, text: "billing@harbor.example.test" });
  assert.deepEqual(form.subject, { on: true, text: "Invoice INV-2048 for November" });
  assert.deepEqual(form.to, { on: false, text: "minh@example.test" });
  assert.equal(form.move.folder, "Inbox/Vendors");
  assert.equal(formProblem(form), null);
});

test("the rule keeps only the conditions that are on", () => {
  const form = suggestRule(message, folders, "Inbox");
  form.subject.on = false;
  form.attachment = true;
  form.markRead = true;
  const rule = ruleFromForm(form);
  assert.deepEqual(rule.conditions, [
    { kind: "from", text: "billing@harbor.example.test" },
    { kind: "attachment", text: "" },
  ]);
  assert.equal(rule.action, "move");
  assert.equal(rule.folder, "Inbox/Vendors");
  form.move.on = false;
  assert.equal(ruleFromForm(form).action, "keep");
  assert.equal(ruleFromForm(form).folder, "");
});

test("a rule needs a name, a condition with text and an action", () => {
  const base = () => suggestRule(message, folders, "Inbox");
  const noName = base();
  noName.name = "  ";
  assert.match(formProblem(noName) ?? "", /name/);
  const none = base();
  none.from.on = false;
  none.subject.on = false;
  assert.match(formProblem(none) ?? "", /condition/);
  const empty = base();
  empty.from.text = " ";
  assert.match(formProblem(empty) ?? "", /Fill in/);
  const idle = base();
  idle.move.on = false;
  assert.match(formProblem(idle) ?? "", /action/);
  idle.markRead = true;
  assert.equal(formProblem(idle), null);
});

test("a message without a sender or subject still gives a usable name", () => {
  const form = suggestRule({ from: [], to: [], subject: null }, [], null);
  assert.equal(form.name, "New rule");
  assert.equal(form.from.on, false);
  assert.equal(form.move.on, false);
});

test("folder paths follow the parents", () => {
  const box = (id, name, parentId) => ({ id, name, role: null, parentId, total: null, unread: null, listComplete: true });
  const all = [box(1, "Inbox", null), box(2, "Vendors", 1)];
  assert.equal(folderPath(all, 2), "Inbox/Vendors");
  assert.equal(folderPath(all, 9), null);
});

test("the match count is worded for one and for many", () => {
  assert.equal(matchWording(1), "1 matches");
  assert.equal(matchWording(4), "4 match");
  assert.equal(matchWording(0), "0 match");
});
