// Unit tests for the menu of the arrow on the primary command (card ux-120).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { NEW_REASONS, firstNewKind, newMenuItems, newMenuKinds, newMenuUsable, newReason } from "../src/lib/newMenu.ts";
import { openFromSearch } from "../src/lib/composerWindow.ts";

const all = { mail: true, calendar: true, book: true };
const labels = (items) => items.map((i) => (i.separator ? `─ ${i.label}` : i.label));

test("Mail lists its own item, then the other modules' in rail order, then the template", () => {
  assert.deepEqual(labels(newMenuItems("mail", all, "⌘N", () => {})), [
    "New message",
    "─ New event",
    "New meeting",
    "New contact",
    "─ Message from template…",
  ]);
});

test("Calendar puts New event and New meeting first", () => {
  assert.deepEqual(labels(newMenuItems("calendar", all, "⌘N", () => {})), [
    "New event",
    "New meeting",
    "─ New message",
    "New contact",
    "─ Message from template…",
  ]);
});

test("Contacts puts New contact and New contact group first; the group is only there", () => {
  assert.deepEqual(labels(newMenuItems("contacts", all, "⌘N", () => {})), [
    "New contact",
    "New contact group",
    "─ New message",
    "New event",
    "New meeting",
    "─ Message from template…",
  ]);
  for (const m of ["mail", "calendar"]) assert.ok(!newMenuKinds(m).flat().includes("contactGroup"));
});

test("No module offers New folder", () => {
  for (const m of ["mail", "calendar", "contacts"]) {
    assert.ok(!labels(newMenuItems(m, all, "", () => {})).some((l) => /folder/i.test(l)));
  }
});

test("Only the first item carries the shortcut, the module's first kind", () => {
  for (const m of ["mail", "calendar", "contacts"]) {
    const items = newMenuItems(m, all, "⌘N", () => {});
    assert.equal(items[0].hint, "⌘N");
    assert.ok(items.slice(1).every((i) => i.hint === undefined));
  }
  assert.equal(firstNewKind("mail"), "message");
  assert.equal(firstNewKind("calendar"), "event");
  assert.equal(firstNewKind("contacts"), "contact");
});

test("Selecting an item runs its kind", () => {
  const ran = [];
  const items = newMenuItems("contacts", all, "", (k) => ran.push(k));
  for (const i of items) i.onselect();
  assert.deepEqual(ran, ["contact", "contactGroup", "message", "event", "meeting", "template"]);
});

test("Without a calendar that can be changed, New event and New meeting are dimmed with the reason", () => {
  const items = newMenuItems("mail", { ...all, calendar: false }, "⌘N", () => {});
  const ev = items.find((i) => i.label === "New event");
  const mt = items.find((i) => i.label === "New meeting");
  for (const i of [ev, mt]) {
    assert.equal(i.disabled, true);
    assert.equal(i.note, "No calendar");
    assert.equal(i.title, NEW_REASONS.calendar.title);
  }
  assert.equal(items.find((i) => i.label === "New message").disabled, undefined);
});

test("Without a mail account, New message and Message from template… are dimmed", () => {
  const items = newMenuItems("calendar", { ...all, mail: false }, "⌘N", () => {});
  for (const label of ["New message", "Message from template…"]) {
    const i = items.find((x) => x.label === label);
    assert.equal(i.disabled, true);
    assert.equal(i.note, "No mail account");
    assert.equal(i.title, "Add a mail account to write messages.");
  }
});

test("A read-only open book dims only New contact group; no writable book dims New contact too", () => {
  const ro = newMenuItems("contacts", { ...all, group: false }, "⌘N", () => {});
  assert.equal(ro.find((i) => i.label === "New contact").disabled, undefined);
  const g = ro.find((i) => i.label === "New contact group");
  assert.equal(g.note, "Read only");
  assert.equal(g.title, "The open address book is read only.");
  assert.deepEqual(newReason("contact", { ...all, book: false }), NEW_REASONS.book);
  assert.deepEqual(newReason("contactGroup", { ...all, book: false }), NEW_REASONS.book);
});

test("The arrow is dimmed only when every item is", () => {
  assert.equal(newMenuUsable("mail", { mail: false, calendar: false, book: true }), true);
  assert.equal(newMenuUsable("mail", { mail: false, calendar: false, book: false }), false);
  assert.equal(newMenuUsable("contacts", { mail: false, calendar: false, book: false, group: true }), false);
});

test("The composer window opens the template picker only for open=template", () => {
  assert.equal(openFromSearch("?window=composer&draft=4&open=template"), "template");
  assert.equal(openFromSearch("?window=composer&draft=4&open=address"), "address");
  assert.equal(openFromSearch("?window=composer&draft=4"), undefined);
  assert.equal(openFromSearch("?window=composer&draft=4&open=other"), undefined);
});
