// Unit tests for the mail view logic; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { STACK_CAP, clickSelection, isMulti, readPlan, shownInSelection, stackOf, viewMode } from "../src/lib/mailview.ts";
import { DEFAULTS, KEYS, loadPrefs, parseDelay } from "../src/lib/prefs.ts";

test("breakpoints: flyout below 1100, one pane below 860, none while unmeasured", () => {
  assert.deepEqual(viewMode(1280, "right"), { flyout: false, single: false, reader: "right" });
  assert.deepEqual(viewMode(1099, "right"), { flyout: true, single: false, reader: "right" });
  assert.deepEqual(viewMode(1100, "bottom"), { flyout: false, single: false, reader: "bottom" });
  assert.equal(viewMode(859, "right").single, true);
  assert.equal(viewMode(860, "right").single, false);
  assert.deepEqual(viewMode(0, "right"), { flyout: false, single: false, reader: "right" });
});

test("with the reading pane off the list and the message take turns at any width", () => {
  assert.equal(viewMode(1600, "off").single, true);
});

const order = [1, 2, 3, 4, 5];
const none = { ids: [], anchor: null };

test("a plain click is not a selection change", () => {
  assert.equal(clickSelection(order, none, 2, 4, { toggle: false, shift: false }), null);
});

test("Cmd-click starts from the open row and toggles", () => {
  const a = clickSelection(order, none, 2, 4, { toggle: true, shift: false });
  assert.deepEqual(a.ids, [2, 4]);
  assert.equal(isMulti(a), true);
  const b = clickSelection(order, a, 2, 2, { toggle: true, shift: false });
  assert.deepEqual(b.ids, [4]);
  assert.equal(isMulti(b), false);
});

test("Shift-click selects the range from the anchor, in either direction", () => {
  const a = clickSelection(order, none, 2, 4, { toggle: false, shift: true });
  assert.deepEqual(a.ids, [2, 3, 4]);
  const b = clickSelection(order, a, 2, 1, { toggle: false, shift: true });
  assert.deepEqual(b.ids, [1, 2]);
});

test("the selection pane shows the row added last (ux-50)", () => {
  // Cmd-click adds 4 to the open row 2: 4 is shown.
  const a = clickSelection(order, none, 2, 4, { toggle: true, shift: false });
  assert.equal(shownInSelection(a), 4);
  // Adding 1 shows 1, although it is first in list order.
  const b = clickSelection(order, a, 2, 1, { toggle: true, shift: false });
  assert.deepEqual(b.ids, [1, 2, 4]);
  assert.equal(shownInSelection(b), 1);
  // Taking out another row keeps 1; taking out 1 falls back to the anchor or the first row.
  const c = clickSelection(order, b, 2, 4, { toggle: true, shift: false });
  assert.equal(shownInSelection(c), 1);
  const d = clickSelection(order, b, 2, 1, { toggle: true, shift: false });
  assert.equal(d.last, null);
  assert.equal(shownInSelection(d), 2);
  // Shift-click shows the clicked end, not the anchor.
  const e = clickSelection(order, none, 2, 5, { toggle: false, shift: true });
  assert.equal(shownInSelection(e), 5);
  // Select all keeps the open row (the anchor); with neither, the first row.
  assert.equal(shownInSelection({ ids: [1, 2, 3], anchor: 3 }), 3);
  assert.equal(shownInSelection({ ids: [1, 2, 3], anchor: null }), 1);
  assert.equal(shownInSelection({ ids: [1, 2, 3], anchor: 9, last: 8 }), 1);
  assert.equal(shownInSelection(none), null);
});

test("the stack holds the other rows in list order, capped, with the rest counted", () => {
  const rows = [1, 2, 3, 4, 5, 6, 7, 8].map((id) => ({ id }));
  const s = stackOf(rows, 3);
  assert.equal(STACK_CAP, 5);
  assert.deepEqual(s.cards.map((r) => r.id), [1, 2, 4, 5, 6]);
  assert.equal(s.more, 2);
  assert.deepEqual(stackOf(rows.slice(0, 3), 1), { cards: [{ id: 2 }, { id: 3 }], more: 0 });
});

test("a row that is gone from the list leaves the selection alone", () => {
  assert.equal(clickSelection(order, none, 2, 99, { toggle: false, shift: true }), null);
});

test("mark as read: at once, after n seconds, never", () => {
  assert.deepEqual(readPlan(0), { kind: "now" });
  assert.deepEqual(readPlan(3), { kind: "after", ms: 3000 });
  assert.deepEqual(readPlan(-1), { kind: "never" });
});


test("the new preferences default to the right pane and marking at once", () => {
  assert.equal(DEFAULTS.readingPane, "right");
  assert.equal(DEFAULTS.markReadAfter, 0);
  const store = (o) => () => ({ getItem: (k) => o[k] ?? null, setItem() {} });
  const p = loadPrefs(store({ [KEYS.readingPane]: "bottom", [KEYS.markReadAfter]: "5" }));
  assert.equal(p.readingPane, "bottom");
  assert.equal(p.markReadAfter, 5);
  assert.equal(loadPrefs(store({ [KEYS.readingPane]: "left", [KEYS.markReadAfter]: "7" })).readingPane, "right");
  assert.equal(parseDelay("7"), 0);
  assert.equal(parseDelay("-1"), -1);
  assert.equal(parseDelay(null), 0);
});

// ux-01: empty folders and searches say what is empty and why.
test("emptyList names the folder and fits its role", async () => {
  const { emptyList } = await import("../src/lib/mailview.ts");
  const trash = emptyList({ name: "Deleted Items", role: "trash" }, null);
  assert.equal(trash.title, "Nothing in Deleted Items");
  assert.equal(trash.icon, "trash");
  assert.equal(emptyList({ name: "Inbox", role: "inbox" }, null).icon, "mail");
  assert.equal(emptyList({ name: "Projects", role: null }, null).text, "Drag messages here, or use Move to.");
  assert.equal(emptyList(null, null).title, "Nothing in this folder");
  const search = emptyList({ name: "Inbox", role: "inbox" }, "planning");
  assert.equal(search.title, "No results");
  assert.match(search.text, /“planning”/);
  assert.match(emptyList(null, "").text, /filters/);
});
