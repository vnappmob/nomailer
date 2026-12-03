// Unit tests for Run rules now and the wording of rules that run on this
// computer on new mail (card p5-14, D82); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { cannotRun, runChoices, startFolder } from "../src/lib/runRules.ts";
import {
  keptConfirm,
  keptTitle,
  ruleSummary,
  runCountLine,
  sortedLine,
  sortedTitle,
} from "../src/settings/summary.ts";

const rule = (over = {}) => ({
  name: "r",
  enabled: true,
  conditions: [{ kind: "from", text: "receipts@" }],
  markRead: true,
  flag: false,
  action: "move",
  folder: "Receipts",
  stop: false,
  ...over,
});
const row = (block, name, r, enabled = true) => ({
  block,
  name,
  enabled,
  rule: r,
  summary: "",
  reason: null,
  canToggle: true,
  webmail: r === null,
});
const rules = {
  folders: ["Inbox", "Receipts", "Family", "Deleted Items"],
  folderRoles: ["inbox", null, null, "trash"],
  rows: [
    row(0, "Receipts", rule()),
    row(1, "Club notices", rule({ folder: "Club" })),
    row(2, "Old promotions", rule({ action: "delete", folder: "" }), false),
    row(3, "Team", rule({ conditions: [{ kind: "cc", text: "team@" }] })),
  ],
};

test("rules that are on are chosen; off rules can be chosen; a missing folder or Cc cannot", () => {
  const c = runChoices(rules);
  assert.deepEqual(
    c.map((x) => [x.name, x.runnable, x.chosen, x.note]),
    [
      ["Receipts", true, true, null],
      ["Club notices", false, false, "Folder not found"],
      ["Old promotions", true, false, "Off"],
      ["Team", false, false, "Runs on new mail only"],
    ],
  );
});

test("a rule only webmail can read cannot run here", () => {
  assert.equal(cannotRun(row(9, "x", null), rules), "Created in webmail");
});

test("a delete rule needs a Trash folder", () => {
  const del = row(5, "Delete", rule({ action: "delete", folder: "" }));
  assert.equal(cannotRun(del, { folders: ["Inbox"], folderRoles: ["inbox"] }), "Folder not found");
  assert.equal(cannotRun(del, { folders: ["Inbox", "Trash"], folderRoles: ["inbox", "trash"] }), null);
});

test("Run in starts at the Inbox", () => {
  assert.equal(startFolder(rules), "Inbox");
  assert.equal(startFolder({ folders: ["Archive", "INBOX"] }), "INBOX");
  assert.equal(startFolder({ folders: [] }), "");
});

test("the count line names the folder", () => {
  assert.equal(runCountLine(23, 412, "Inbox"), "23 of 412 messages in Inbox match the chosen rules.");
  assert.equal(runCountLine(0, 412, "Inbox"), "No messages in Inbox match the chosen rules.");
});

test("rules that run on new mail move into server folders, not folders on this computer", () => {
  const r = rule();
  assert.equal(ruleSummary(r, true, rules.folders, true), 'Sender contains "receipts@" · move to Receipts, mark as read');
  assert.equal(ruleSummary(r, true, rules.folders), 'Sender contains "receipts@" · move to Receipts (on this computer), mark as read');
  assert.equal(ruleSummary(rule({ folder: "Club" }), true, rules.folders, true), 'Sender contains "receipts@" · move to Club (not found), mark as read');
});

test("kept rules and the status-bar line", () => {
  assert.equal(keptTitle(4), "4 rules from this computer are no longer used.");
  assert.equal(keptTitle(1), "1 rule from this computer is no longer used.");
  assert.equal(keptConfirm(4), "Delete the 4 rules kept on this computer? This cannot be undone.");
  assert.equal(sortedLine(9), "Rules moved 9 new messages");
  assert.equal(sortedLine(1), "Rules moved 1 new message");
  assert.equal(
    sortedTitle("Personal", [
      { name: "Receipts", count: 6 },
      { name: "Family", count: 3 },
    ]),
    "Personal: Receipts 6, Family 3. Click to show the rules.",
  );
});

test("the progress line of Run rules now", async () => {
  const { runningLine } = await import("../src/settings/summary.ts");
  assert.equal(runningLine(12, 23), "Running rules · 12 of 23");
});
