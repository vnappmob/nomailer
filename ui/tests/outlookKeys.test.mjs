// Unit tests for the Outlook keyboard batch (ux-16, ux-17, ux-23, ux-24): the
// key mapping of the new actions on macOS and elsewhere, keyboard selection in
// the list and the last undo. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { SHORTCUTS, shortcutFor, shortcutLabel } from "../src/lib/shortcuts.ts";
import { UNDO_KEEP_MS, extendSelection, selectAllRows, undoable } from "../src/lib/listKeys.ts";

/** A key event: `mod` is Cmd on macOS and Ctrl elsewhere. */
function key(k, { mac = false, mod = false, shift = false, alt = false, ctrl = false, meta = false, code = "" } = {}) {
  return {
    key: k,
    code,
    shiftKey: shift,
    altKey: alt,
    metaKey: meta || (mac && mod),
    ctrlKey: ctrl || (!mac && mod),
  };
}

const on = (mac) => (k, o = {}) => shortcutFor(key(k, { ...o, mac }), mac);
const mac = on(true);
const win = on(false);

test("Cmd/Ctrl+A is Select all, Shift+arrows extend, plain arrows still move", () => {
  assert.equal(mac("a", { mod: true }), "selectAll");
  assert.equal(win("a", { mod: true }), "selectAll");
  assert.equal(win("A", { mod: true }), "selectAll");
  // Ctrl+A on a Mac is the emacs key for the start of a line, not Select all.
  assert.equal(mac("a", { ctrl: true }), null);
  for (const f of [mac, win]) {
    assert.equal(f("ArrowDown", { shift: true }), "extendDown");
    assert.equal(f("ArrowUp", { shift: true }), "extendUp");
    assert.equal(f("ArrowDown"), "next");
    assert.equal(f("ArrowUp"), "previous");
  }
});

test("Cmd/Ctrl+Z is Undo; Cmd/Ctrl+Shift+Z is not", () => {
  assert.equal(mac("z", { mod: true }), "undo");
  assert.equal(win("z", { mod: true }), "undo");
  assert.equal(mac("z", { mod: true, shift: true }), null);
  assert.equal(win("z", { mod: true, shift: true }), null);
});

test("the Outlook for Windows keys are bound on Windows and Linux", () => {
  assert.equal(win("Delete", { shift: true }), "deletePermanently");
  assert.equal(win("Delete"), "delete");
  assert.equal(win("G", { mod: true, shift: true }), "followUp");
  assert.equal(win("y", { mod: true }), "goToFolder");
  assert.equal(win("I", { mod: true, shift: true }), "goInbox");
  assert.equal(win(".", { mod: true }), "next");
  assert.equal(win(",", { mod: true }), "previous");
  assert.equal(win("F3"), "search");
  assert.equal(win("e", { mod: true }), "search");
});

test("on macOS the Windows-only Outlook keys stay unbound, and Cmd+, stays free for Settings", () => {
  assert.equal(mac("g", { mod: true, shift: true }), null);
  assert.equal(mac("y", { mod: true }), null);
  assert.equal(mac("i", { mod: true, shift: true }), null);
  assert.equal(mac(".", { mod: true }), null);
  assert.equal(mac(",", { mod: true }), null);
  assert.equal(mac("F3"), null);
  // The Windows keys pressed with Ctrl on a Mac are nothing either.
  assert.equal(mac("y", { ctrl: true }), null);
});

test("Outlook for Mac keys (ux-22): read, unread, mark all read, move, delete permanently", () => {
  assert.equal(mac("t", { mod: true }), "markRead");
  assert.equal(mac("T", { mod: true, shift: true }), "markUnread");
  assert.equal(mac("u", { mod: true }), "markUnread");
  assert.equal(mac("†", { mod: true, alt: true, code: "KeyT" }), "markAllRead");
  assert.equal(mac("M", { mod: true, shift: true }), "moveTo");
  assert.equal(mac("v", { mod: true, shift: true }), "moveTo");
  assert.equal(mac("Backspace", { shift: true }), "deletePermanently");
  assert.equal(mac("Delete", { shift: true }), "deletePermanently");
  // Windows and Linux are unchanged.
  assert.equal(win("q", { mod: true }), "markRead");
  assert.equal(win("t", { mod: true }), null);
  assert.equal(win("t", { mod: true, alt: true, code: "KeyT" }), null);
  assert.equal(win("m", { mod: true, shift: true }), null);
});

test("Outlook for Mac follow-up and navigation keys use the Control key (ux-22)", () => {
  const expected = { 1: "followToday", 2: "followTomorrow", 3: "followThisWeek", 4: "followNextWeek", 5: "followNoDate", 6: "followUp", 0: "followComplete" };
  for (const [k, action] of Object.entries(expected)) {
    assert.equal(mac(k, { ctrl: true }), action, `Ctrl+${k}`);
    // Cmd+digit is Go to Mail/Calendar/Contacts; plain digits are nothing.
    assert.equal(mac(k), null);
    assert.equal(win(k, { ctrl: true }), k === "1" || k === "2" || k === "3" ? "go" + ["", "Mail", "Calendar", "Contacts"][Number(k)] : null);
  }
  assert.equal(mac("=", { ctrl: true }), "followReminder");
  assert.equal(mac("]", { ctrl: true }), "next");
  assert.equal(mac("[", { ctrl: true }), "previous");
  // Control keys that the system turns into other characters match by physical key.
  assert.equal(mac("\u001d", { ctrl: true, code: "BracketRight" }), "next");
  // Control together with Cmd or Option is not a follow-up key.
  assert.equal(mac("5", { ctrl: true, mod: true }), null);
  assert.equal(mac("5", { ctrl: true, alt: true, code: "Digit5" }), null);
  assert.equal(win("5", { ctrl: true }), null);
});

test("composer keys: Escape closes, Cmd/Ctrl+S saves the draft", () => {
  for (const f of [mac, win]) {
    assert.equal(f("Escape"), "closeComposer");
    assert.equal(f("s", { mod: true }), "saveDraft");
    assert.equal(f("Enter", { mod: true }), "send");
  }
});

test("no two actions share a binding on a platform", () => {
  for (const side of ["mac", "other"]) {
    const seen = new Map();
    for (const s of SHORTCUTS) {
      for (const b of s[side] ?? []) {
        const id = `${b.key.toLowerCase()}|${!!b.mod}|${!!b.shift}|${!!b.alt}|${!!b.ctrl}`;
        assert.ok(!seen.has(id), `${side}: ${s.action} and ${seen.get(id)} share ${id}`);
        seen.set(id, s.action);
      }
    }
  }
});

test("labels for the new keys", () => {
  assert.equal(shortcutLabel("selectAll", true), "⌘A");
  assert.equal(shortcutLabel("selectAll", false), "Ctrl+A");
  assert.equal(shortcutLabel("undo", true), "⌘Z");
  assert.equal(shortcutLabel("deletePermanently", false), "Shift+Delete");
  assert.equal(shortcutLabel("deletePermanently", true), "⇧⌫");
  assert.equal(shortcutLabel("markRead", true), "⌘T");
  assert.equal(shortcutLabel("markUnread", true), "⇧⌘T");
  assert.equal(shortcutLabel("markAllRead", true), "⌥⌘T");
  assert.equal(shortcutLabel("markAllRead", false), "");
  assert.equal(shortcutLabel("moveTo", true), "⇧⌘M");
  assert.equal(shortcutLabel("followNoDate", true), "⌃5");
  assert.equal(shortcutLabel("followReminder", true), "⌃=");
  assert.equal(shortcutLabel("next", true), "↓");
  assert.equal(shortcutLabel("followUp", true), "⌃6");
  assert.equal(shortcutLabel("followUp", false), "Ctrl+Shift+G");
  assert.equal(shortcutLabel("goToFolder", false), "Ctrl+Y");
  assert.equal(shortcutLabel("goInbox", false), "Ctrl+Shift+I");
  assert.equal(shortcutLabel("saveDraft", true), "⌘S");
  assert.equal(shortcutLabel("closeComposer", false), "Escape");
});

const order = [10, 11, 12, 13, 14];

test("Select all takes every loaded row and keeps the anchor", () => {
  assert.deepEqual(selectAllRows(order, { ids: [], anchor: null }, 12), { ids: order, anchor: 12 });
  assert.deepEqual(selectAllRows(order, { ids: [11, 13], anchor: 13 }, 12), { ids: order, anchor: 13 });
  assert.deepEqual(selectAllRows(order, { ids: [], anchor: null }, null), { ids: order, anchor: 10 });
  // An anchor that left the list is replaced.
  assert.deepEqual(selectAllRows(order, { ids: [], anchor: 99 }, null), { ids: order, anchor: 10 });
  assert.equal(selectAllRows([10], { ids: [], anchor: null }, 10), null);
  assert.equal(selectAllRows([], { ids: [], anchor: null }, null), null);
});

test("Shift+Down and Shift+Up extend from the open row and shrink back", () => {
  const none = { ids: [], anchor: 12 };
  const down = extendSelection(order, none, 12, 1);
  assert.deepEqual(down, { selection: { ids: [12, 13], anchor: 12, last: 13 }, lead: 13 });
  const down2 = extendSelection(order, down.selection, 12, 1);
  assert.deepEqual(down2, { selection: { ids: [12, 13, 14], anchor: 12, last: 14 }, lead: 14 });
  // At the end of the list nothing changes.
  assert.equal(extendSelection(order, down2.selection, 12, 1), null);
  // Up shrinks towards the anchor, then grows past it.
  const back = extendSelection(order, down2.selection, 12, -1);
  assert.deepEqual(back, { selection: { ids: [12, 13], anchor: 12, last: 13 }, lead: 13 });
  const one = extendSelection(order, back.selection, 12, -1);
  assert.deepEqual(one, { selection: { ids: [12], anchor: 12, last: 12 }, lead: 12 });
  const up = extendSelection(order, { ids: [], anchor: 12 }, 12, -1);
  assert.deepEqual(up, { selection: { ids: [11, 12], anchor: 12, last: 11 }, lead: 11 });
  const up2 = extendSelection(order, up.selection, 12, -1);
  assert.deepEqual(up2, { selection: { ids: [10, 11, 12], anchor: 12, last: 10 }, lead: 10 });
  assert.equal(extendSelection(order, up2.selection, 12, -1), null);
});

test("Shift+arrow after a Shift-click extends from the click's anchor", () => {
  // Shift-click from 11 to 13: anchor 11, moving end 13.
  const r = extendSelection(order, { ids: [11, 12, 13], anchor: 11 }, 11, 1);
  assert.deepEqual(r, { selection: { ids: [11, 12, 13, 14], anchor: 11, last: 14 }, lead: 14 });
  // Nothing open and nothing selected: nothing to extend.
  assert.equal(extendSelection(order, { ids: [], anchor: null }, null, 1), null);
});

test("the last undo stays for UNDO_KEEP_MS", () => {
  const last = { text: "Message deleted", at: 1_000, run: () => {} };
  assert.equal(undoable(null, 2_000), null);
  assert.equal(undoable(last, 1_000), last);
  assert.equal(undoable(last, 1_000 + UNDO_KEEP_MS), last);
  assert.equal(undoable(last, 1_001 + UNDO_KEEP_MS), null);
  assert.equal(UNDO_KEEP_MS, 60_000);
});
