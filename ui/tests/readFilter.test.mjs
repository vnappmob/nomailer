import assert from "node:assert/strict";
import test from "node:test";
import {
  emptyFiltered,
  filterAccessibleName,
  filterButtonLabel,
  incompleteNote,
  listedState,
  noteRead,
  READ_FILTERS,
  releaseFolder,
  releaseMoved,
} from "../src/lib/readFilter.ts";

const row = (id, unread, extra = {}) => ({ id, subject: `S${id}`, from: [], receivedAt: id, unread, flagged: false, preview: null, ...extra });

test("the button says Filter until something is filtered", () => {
  assert.equal(filterButtonLabel("all"), "Filter");
  assert.equal(filterButtonLabel("unread"), "Unread");
  assert.equal(filterButtonLabel("read"), "Read");
  assert.equal(filterAccessibleName("all"), "Filter: all messages");
  assert.equal(filterAccessibleName("unread"), "Filter: unread");
});

test("the menu lists every choice once, All first", () => {
  assert.deepEqual(
    READ_FILTERS.map((f) => f.label),
    ["All", "Unread", "Read", "Flagged", "To me", "Has attachments"],
  );
  assert.equal(new Set(READ_FILTERS.map((f) => f.value)).size, READ_FILTERS.length);
});

test("the button and its name follow the new choices", () => {
  assert.equal(filterButtonLabel("flagged"), "Flagged");
  assert.equal(filterButtonLabel("toMe"), "To me");
  assert.equal(filterButtonLabel("attachments"), "Has attachments");
  assert.equal(filterAccessibleName("toMe"), "Filter: to me");
  assert.equal(filterAccessibleName("attachments"), "Filter: has attachments");
});

test("every choice but All has an empty state, and the incomplete note says what is shown", () => {
  assert.equal(emptyFiltered("unread")?.title, "No unread messages");
  assert.equal(emptyFiltered("read")?.title, "No read messages");
  assert.equal(emptyFiltered("flagged")?.title, "No flagged messages");
  assert.equal(emptyFiltered("toMe")?.title, "No messages to you");
  assert.equal(emptyFiltered("toMe")?.text, "Messages with your address in To or Cc will appear here.");
  assert.equal(emptyFiltered("attachments")?.title, "No messages with attachments");
  assert.equal(emptyFiltered("all"), null);
  assert.equal(incompleteNote("all"), null);
  assert.equal(incompleteNote("unread"), "Showing unread messages loaded so far.");
  assert.equal(incompleteNote("flagged"), "Showing flagged messages loaded so far.");
  assert.equal(incompleteNote("toMe"), "Showing messages to you loaded so far.");
  assert.equal(incompleteNote("attachments"), "Showing messages with attachments loaded so far.");
});

const list = (filter, extra = {}) => listedState({ searching: false, searchUnread: false, unreadView: false, filter, ...extra });

test("a list is about a read state under Unread and Read, in the Unread view and with a search's Unread toggle", () => {
  assert.equal(list("unread"), "unread");
  assert.equal(list("read"), "read");
  for (const other of ["all", "flagged", "toMe", "attachments"]) {
    assert.equal(list(other), null);
    assert.equal(list(other, { unreadView: true }), "unread");
  }
  // While a search shows, its own toggle counts and nothing else.
  assert.equal(list("unread", { searching: true, unreadView: true }), null);
  assert.equal(list("all", { searching: true, searchUnread: true }), "unread");
});

test("reading holds a message under Unread, and marking it unread makes it an ordinary row", () => {
  const held = new Map();
  noteRead(held, "unread", 3, [1], true);
  noteRead(held, "unread", 4, [1], true);
  assert.deepEqual([...held], [[3, [1]], [4, [1]]]);
  noteRead(held, "unread", 3, [1], false);
  assert.deepEqual([...held.keys()], [4]);
});

test("under Read it is the other way round, and a list of both holds nothing", () => {
  const held = new Map();
  noteRead(held, "read", 3, [1], false);
  assert.deepEqual([...held.keys()], [3]);
  noteRead(held, "read", 3, [1], true);
  noteRead(held, null, 5, [1], true);
  assert.equal(held.size, 0);
});

test("a held message that left its folder is released, one that gained a folder is not", () => {
  const held = new Map([[3, [1]], [4, [1]], [5, [1]], [6, [1]]]);
  const rows = [
    row(2, true, { mailboxIds: [2] }),
    row(3, false, { mailboxIds: [2] }),
    row(4, false, { mailboxIds: [1, 2] }),
    // Moved, and unread again elsewhere: an ordinary unread row.
    row(5, true, { mailboxIds: [2] }),
    // A list of one folder does not say where its rows are.
    row(6, false),
  ];
  assert.deepEqual(releaseMoved(held, rows).map((r) => r.id), [2, 4, 5, 6]);
  assert.deepEqual([...held.keys()], [4, 6]);
});

test("marking a folder read releases what is held from it only", () => {
  const held = new Map([[3, [1]], [4, [2]], [5, [1, 2]]]);
  releaseFolder(held, 1);
  assert.deepEqual([...held.keys()], [4]);
});
