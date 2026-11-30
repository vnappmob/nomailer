// Unit tests for folders created on POP accounts (card p6-03, D74); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  folderNotFound,
  folderPath,
  newFolderPlaces,
  newFolderProblem,
  popDeleteQuestion,
  popEmptyQuestion,
  popForeverQuestion,
  rulePicker,
  rulesInto,
  rulesNotice,
} from "../src/lib/popFolders.ts";

const box = (id, name, parentId = null, extra = {}) => ({
  id,
  name,
  role: null,
  parentId,
  total: 0,
  unread: 0,
  listComplete: true,
  ...extra,
});

const MAILBOXES = [
  box(1, "Inbox", null, { role: "inbox" }),
  box(5, "Trash", null, { role: "trash" }),
  box(10, "Orders"),
  box(11, "Deliveries"),
  box(12, "Returns", 11),
  box(20, "On this computer", null, { local: true }),
  box(21, "Inbox", 20, { local: true }),
];

test("Put it in lists the top level, then the account's own folders as a tree", () => {
  const places = newFolderPlaces("Harbor Shop", MAILBOXES);
  assert.deepEqual(
    places.map((p) => [p.id, p.label, p.depth]),
    [
      [null, "Harbor Shop · top level", 0],
      [11, "Deliveries", 1],
      [12, "Returns", 2],
      [1, "Inbox", 1],
      [10, "Orders", 1],
      [5, "Trash", 1],
    ],
  );
});

test("a new folder's name is checked against its siblings without regard to case", () => {
  assert.equal(newFolderProblem("  ", null, MAILBOXES), "Enter a name for the folder.");
  assert.equal(newFolderProblem("orders", null, MAILBOXES), "There is already a folder named “Orders” here.");
  assert.equal(newFolderProblem("Orders", 11, MAILBOXES), null);
  assert.equal(newFolderProblem("returns", 11, MAILBOXES), "There is already a folder named “Returns” here.");
  assert.match(newFolderProblem("a\u0007b", null, MAILBOXES), /not valid/);
  assert.match(newFolderProblem("x".repeat(256), null, MAILBOXES), /not valid/);
  assert.match(newFolderProblem("Orders/2026", null, MAILBOXES), /\u201c\/\u201d/);
});

test("paths and the rules that file into a folder or one under it", () => {
  assert.equal(folderPath(MAILBOXES, 12), "Deliveries/Returns");
  assert.equal(folderPath(MAILBOXES, 12, "."), "Deliveries.Returns");
  const rules = {
    local: true,
    rows: [
      { name: "Couriers", rule: { action: "move", folder: "Deliveries/Returns" } },
      { name: "Deliveries", rule: { action: "move", folder: "Deliveries" } },
      { name: "Lookalike", rule: { action: "move", folder: "Deliveries2" } },
      { name: "Webmail", rule: null },
    ],
  };
  assert.deepEqual(rulesInto(rules, "Deliveries"), ["Couriers", "Deliveries"]);
  assert.deepEqual(rulesInto(rules, "Deliveries/Returns"), ["Couriers"]);
  assert.deepEqual(rulesInto({ ...rules, local: false }, "Deliveries"), []);
  assert.deepEqual(rulesInto(null, "Deliveries"), []);
  assert.equal(rulesNotice([]), null);
  assert.equal(
    rulesNotice(["Order confirmations"]),
    "The rule “Order confirmations” files mail into this folder. Until you choose another folder, that mail stays in the Inbox.",
  );
  assert.equal(
    rulesNotice(["a", "b", "c"]),
    "3 rules file mail into this folder. Until you choose another folder, that mail stays in the Inbox.",
  );
});

test("the delete dialogs say what the approved screens say", () => {
  assert.deepEqual(popDeleteQuestion("Orders", 128), {
    title: "Delete folder “Orders”?",
    text: "The folder and its 128 messages move to Deleted Items. You can move it back from there.",
    action: "Delete",
  });
  assert.equal(popDeleteQuestion("Orders", 0).text, "The folder moves to Deleted Items. You can move it back from there.");
  assert.deepEqual(popForeverQuestion("Orders", 128, ["Returns"], true), {
    title: "Delete “Orders” for good?",
    text: "Its 128 messages and the folder “Returns” in it are deleted from this computer. Copies left on the mail server are deleted too.",
    warning: "This can’t be undone.",
    action: "Delete for good",
  });
  assert.equal(
    popForeverQuestion("Orders", 1, [], false).text,
    "Its message is deleted from this computer. They are no longer on the mail server.",
  );
  assert.equal(
    popForeverQuestion("Orders", 0, ["A", "B"], true).text,
    "The 2 folders in it are deleted from this computer. Copies left on the mail server are deleted too.",
  );
  assert.equal(
    popEmptyQuestion("Trash", 1204, 2, true).text,
    "The 1,204 messages and 2 folders in Trash are deleted from this computer. Copies left on the mail server are deleted too.",
  );
  assert.equal(popEmptyQuestion("Trash", 1, 0, true).text.startsWith("The 1 message in Trash is deleted"), true);
});

test("the rule editor lists standard folders, the user's folders as a tree, then New folder", () => {
  const folders = ["Inbox", "Drafts", "Sent", "Archive", "Junk", "Trash", "Orders", "Deliveries", "Deliveries/Returns"];
  const roles = ["inbox", "drafts", "sent", "archive", "junk", "trash", null, null, null];
  const list = rulePicker(folders, roles);
  assert.deepEqual(
    list.map((e) => (e.kind === "folder" ? `${"  ".repeat(e.depth)}${e.label}` : e.kind)),
    ["Inbox", "Sent", "Archive", "Junk", "Trash", "separator", "Deliveries", "  Returns", "Orders", "separator", "new"],
  );
  assert.equal(list.find((e) => e.label === "Returns").value, "Deliveries/Returns");
  // Without the user's folders: no empty section.
  assert.deepEqual(
    rulePicker(folders.slice(0, 6), roles.slice(0, 6)).map((e) => e.kind),
    ["folder", "folder", "folder", "folder", "folder", "separator", "new"],
  );
  // An older shell without roles: the folders as they come.
  assert.deepEqual(rulePicker(["Inbox"], undefined).map((e) => e.label), ["Inbox"]);
});

test("a local rule whose folder is gone is marked", () => {
  const rules = { local: true, folders: ["Inbox", "Orders"] };
  assert.equal(folderNotFound({ action: "move", folder: "Returns" }, rules), true);
  assert.equal(folderNotFound({ action: "move", folder: "Orders" }, rules), false);
  assert.equal(folderNotFound({ action: "delete", folder: "" }, rules), false);
  assert.equal(folderNotFound({ action: "move", folder: "Returns" }, { ...rules, local: false }), false);
});
