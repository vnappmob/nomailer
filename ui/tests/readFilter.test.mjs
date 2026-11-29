import assert from "node:assert/strict";
import test from "node:test";
import {
  emptyFiltered,
  filterAccessibleName,
  filterButtonLabel,
  holdRows,
  holdsReadChanges,
  incompleteNote,
  READ_FILTERS,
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

test("only the read states hold a row whose read state changed", () => {
  assert.equal(holdsReadChanges("unread"), true);
  assert.equal(holdsReadChanges("read"), true);
  for (const other of ["all", "flagged", "toMe", "attachments"]) assert.equal(holdsReadChanges(other), false);
  const previous = [row(3, true)];
  for (const other of ["flagged", "toMe", "attachments"]) assert.deepEqual(holdRows(previous, [], new Set([3]), other), []);
});

test("a held row stays in place, shown read, under Unread", () => {
  const previous = [row(4, true), row(3, true), row(2, true)];
  const next = [row(4, true), row(2, true)];
  const shown = holdRows(previous, next, new Set([3]), "unread");
  assert.deepEqual(shown.map((r) => [r.id, r.unread]), [[4, true], [3, false], [2, true]]);
});

test("a row that is not held leaves, and a held row that is listed is untouched", () => {
  const previous = [row(4, true), row(3, true)];
  assert.deepEqual(holdRows(previous, [row(4, true)], new Set(), "unread").map((r) => r.id), [4]);
  const listed = [row(4, true), row(3, true)];
  assert.deepEqual(holdRows(previous, listed, new Set([3]), "unread"), listed);
});

test("under Read a held row is shown unread; conversation counts follow", () => {
  const previous = [row(5, false, { count: 3, unreadCount: 0 })];
  const shown = holdRows(previous, [], new Set([5]), "read");
  assert.equal(shown[0].unread, true);
  assert.equal(shown[0].unreadCount, 1);
  const read = holdRows([row(6, true, { count: 2, unreadCount: 2 })], [], new Set([6]), "unread");
  assert.equal(read[0].unreadCount, 0);
});

test("nothing is held without a filter", () => {
  const previous = [row(2, true)];
  assert.deepEqual(holdRows(previous, [], new Set([2]), "all"), []);
});

test("a held row past the end of the new list goes last", () => {
  const shown = holdRows([row(9, true), row(8, true), row(7, true)], [row(9, true)], new Set([7]), "unread");
  assert.deepEqual(shown.map((r) => r.id), [9, 7]);
});
