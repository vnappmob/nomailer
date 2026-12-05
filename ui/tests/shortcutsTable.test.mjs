// Unit tests for the rows of Settings > Keyboard shortcuts (ux-22): every
// action is listed once, from the table the handlers use. `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { SHORTCUTS } from "../src/lib/shortcuts.ts";
import { GROUPS, GROUP_OF, filterRows, macCaps, shortcutRows, windowsCaps } from "../src/lib/shortcutsTable.ts";

test("every action of the key table has a group and one row", () => {
  const rows = shortcutRows();
  assert.equal(rows.length, SHORTCUTS.length);
  for (const r of rows) assert.ok(GROUPS.includes(GROUP_OF[r.action]), r.action);
  assert.equal(new Set(rows.map((r) => r.action)).size, rows.length);
});

test("key caps follow the design", () => {
  assert.deepEqual(macCaps("⇧⌘T"), ["⇧", "⌘", "T"]);
  assert.deepEqual(macCaps("F9"), ["F9"]);
  assert.deepEqual(macCaps("⌃5"), ["⌃", "5"]);
  assert.deepEqual(windowsCaps("Ctrl+Shift+R"), ["Ctrl", "⇧", "R"]);
});

test("rows are read from the key table", () => {
  const by = (a) => shortcutRows().find((r) => r.action === a);
  assert.deepEqual(by("markRead").mac, ["⌘", "T"]);
  assert.deepEqual(by("markRead").windows, ["Ctrl", "Q"]);
  assert.deepEqual(by("markAllRead").windows, []);
  assert.deepEqual(by("markUnread").alsoMac, ["⌘U"]);
  assert.deepEqual(by("goToFolder").mac, []);
});

test("the filter finds by name and by keys", () => {
  const rows = shortcutRows();
  const names = (q) => filterRows(rows, q).map((r) => r.action);
  assert.equal(filterRows(rows, "").length, rows.length);
  assert.ok(names("mark as read").includes("markRead"));
  assert.ok(names("⌘T").includes("markRead"));
  assert.ok(names("ctrl q").includes("markRead"));
  assert.ok(names("Ctrl+Q").includes("markRead"));
  assert.ok(names("⌃5").includes("followNoDate"));
  assert.deepEqual(names("zzzz"), []);
});
