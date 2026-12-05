import assert from "node:assert/strict";
import test from "node:test";
import { folderHint, folderNames, withDisplayNames } from "../src/lib/folderNames.ts";
import { filterTree } from "../src/lib/moveTargets.ts";

const box = (id, name, role = null) => ({ id, name, role, parentId: null, total: 0, unread: 0, listComplete: true });

test("special folders are shown under the name of their role", () => {
  const list = withDisplayNames([
    box(1, "INBOX", "inbox"),
    box(2, "Drafts", "drafts"),
    box(3, "Sent", "sent"),
    box(4, "Archives", "archive"),
    box(5, "Spam", "junk"),
    box(6, "Trash", "trash"),
    box(7, "Receipts"),
    box(8, "Snoozed", "snoozed"),
  ]);
  assert.deepEqual(
    list.map((m) => m.name),
    ["Inbox", "Drafts", "Sent Items", "Archive", "Junk Email", "Deleted Items", "Receipts", "Snoozed"],
  );
  // The server's name is kept only where it differs by more than letter case.
  assert.deepEqual(
    list.map((m) => m.serverName),
    [undefined, undefined, "Sent", "Archives", "Spam", "Trash", undefined, undefined],
  );
});

test("Gmail: Trash and Spam are renamed, All Mail keeps its name", () => {
  const list = withDisplayNames([box(1, "INBOX", "inbox"), box(2, "All Mail"), box(3, "Spam", "junk"), box(4, "Trash", "trash")]);
  assert.deepEqual(
    list.map((m) => m.name),
    ["Inbox", "All Mail", "Junk Email", "Deleted Items"],
  );
});

test("a second folder with a role keeps the server's name", () => {
  const list = withDisplayNames([box(1, "Trash", "trash"), box(2, "Bin", "trash")]);
  assert.deepEqual(
    list.map((m) => m.name),
    ["Deleted Items", "Bin"],
  );
});

test("a user's folder named like an Outlook folder keeps its name and is told apart by its tooltip", () => {
  const list = withDisplayNames([box(1, "Trash", "trash"), box(2, "Deleted Items")]);
  assert.deepEqual(
    list.map((m) => m.name),
    ["Deleted Items", "Deleted Items"],
  );
  assert.equal(folderHint(list[0], list), "Deleted Items · Trash on the server");
  assert.equal(folderHint(list[1], list), "Deleted Items · your folder");
  assert.equal(folderHint(box(3, "Receipts"), list), null);
  assert.equal(folderHint(withDisplayNames([box(1, "Drafts", "drafts")])[0], []), null);
});

test("Move to finds a folder by the shown name and the server's", () => {
  const tree = withDisplayNames([box(1, "Trash", "trash"), box(2, "Receipts")]).map((mailbox) => ({ mailbox, depth: 0 }));
  assert.deepEqual(filterTree(tree, "deleted").map((n) => n.mailbox.id), [1]);
  assert.deepEqual(filterTree(tree, "trash").map((n) => n.mailbox.id), [1]);
  assert.deepEqual(folderNames(tree[0].mailbox), ["Deleted Items", "Trash"]);
});
