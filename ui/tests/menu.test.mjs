// Unit tests for the macOS menu bar's mail commands (ux-06): the table in
// apps/desktop/src/menu.rs against the shortcut table, and which commands
// apply to the main window's state. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { SHORTCUTS } from "../src/lib/shortcuts.ts";
import { MENU_ACTIONS, isMenuAction, menuState } from "../src/lib/menuState.ts";

const rust = readFileSync(new URL("../../apps/desktop/src/menu.rs", import.meta.url), "utf8");
const entries = [...rust.matchAll(/\(Some\("(\w+)"\), "([^"]+)", (?:Some\("([^"]+)"\)|None)\)/g)].map((m) => ({
  action: m[1],
  title: m[2],
  accel: m[3] ?? null,
}));

/** A Tauri accelerator ("Cmd+Shift+R") as a shortcut binding. */
function binding(accel) {
  const parts = accel.split("+");
  const key = parts.pop();
  return {
    key: key.length === 1 ? key.toLowerCase() : key,
    mod: parts.includes("Cmd"),
    shift: parts.includes("Shift"),
    alt: parts.includes("Alt") || parts.includes("Option"),
  };
}

const norm = (b) => ({ key: b.key.length === 1 ? b.key.toLowerCase() : b.key, mod: !!b.mod, shift: !!b.shift, alt: !!b.alt });

test("the menu holds exactly the UI's menu actions, in order", () => {
  assert.deepEqual(entries.map((e) => e.action), [...MENU_ACTIONS]);
});

/** Actions whose macOS binding the menu bar must not take: ⌘T is the font panel in the composer. */
const NO_MENU_KEY = ["markRead"];

test("every menu key is the action's macOS binding in shortcuts.ts", () => {
  for (const e of entries) {
    const s = SHORTCUTS.find((x) => x.action === e.action);
    assert.ok(s, `${e.action} is in the shortcut table`);
    if (e.accel === null && NO_MENU_KEY.includes(e.action)) {
      // Bound on macOS but deliberately without a key equivalent in the menu bar (see menu.rs).
      assert.ok(s.mac, `${e.action} has a macOS binding`);
      continue;
    }
    if (e.accel === null) {
      // Only where macOS has no binding, or only bindings without a modifier
      // that a menu key equivalent could take from text fields.
      assert.ok(s.mac === null || s.mac.every((b) => !b.mod), `${e.action} shows no key`);
      continue;
    }
    assert.ok(s.mac, `${e.action} has a macOS binding`);
    assert.deepEqual(binding(e.accel), norm(s.mac[0]), e.action);
  }
});

test("menu actions are recognised; anything else is not", () => {
  assert.equal(isMenuAction("reply"), true);
  assert.equal(isMenuAction("goMail"), false);
  assert.equal(isMenuAction("bogus"), false);
});

const base = { account: true, mail: true, composing: false, selected: null, multi: [], canDeleteMany: true, printable: false };

test("without an account nothing applies; without a selection only New Message, Check Mail and Open Message File", () => {
  assert.deepEqual(menuState({ ...base, account: false }), []);
  assert.deepEqual(menuState(base), ["new", "sync", "openFile", "myDay"]);
});

test("outside Mail only Check Mail and Open Message File apply, and Print when something can be printed", () => {
  assert.deepEqual(menuState({ ...base, mail: false, selected: { unread: true } }), ["sync", "openFile"]);
  assert.deepEqual(menuState({ ...base, mail: false, printable: true }), ["sync", "openFile", "print"]);
});

test("one selected message: the message commands and the read command that changes it", () => {
  assert.deepEqual(menuState({ ...base, printable: true, selected: { unread: true } }), [
    "new", "sync", "reply", "replyAll", "forward", "markRead", "flag", "moveTo", "delete", "openFile", "print", "myDay",
  ]);
  assert.deepEqual(menuState({ ...base, selected: { unread: false } }), [
    "new", "sync", "reply", "replyAll", "forward", "markUnread", "flag", "moveTo", "delete", "openFile", "myDay",
  ]);
});

test("a multiple selection: no replies; Delete only where the folder allows it", () => {
  const multi = [{ unread: true }, { unread: false }];
  assert.deepEqual(menuState({ ...base, multi }), ["new", "sync", "markRead", "markUnread", "flag", "moveTo", "delete", "openFile", "myDay"]);
  assert.deepEqual(menuState({ ...base, multi, canDeleteMany: false }), ["new", "sync", "markRead", "markUnread", "flag", "moveTo", "openFile", "myDay"]);
  assert.deepEqual(menuState({ ...base, multi: [{ unread: false }, { unread: false }] }), ["new", "sync", "markUnread", "flag", "moveTo", "delete", "openFile", "myDay"]);
});

test("while a composer is open in the reading pane, message commands wait", () => {
  assert.deepEqual(menuState({ ...base, composing: true, selected: { unread: true } }), ["new", "sync", "openFile", "myDay"]);
});
