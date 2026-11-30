import { test } from "node:test";
import assert from "node:assert/strict";

import { addToBox, contactRows, directoryRows, filterRows, groupRows, rangeKeys, resolveRow } from "../src/lib/addressPicker.ts";
import { SHORTCUTS, shortcutFor, shortcutLabel } from "../src/lib/shortcuts.ts";

const card = (id, name, emails, members = []) => ({ id, displayName: name, emails: emails.map((value) => ({ value })), members });
const cards = [
  card(1, "Avery Example", ["not an address", "avery@example.test"]),
  card(2, "Dana Test", []),
  card(3, "Casey Sample", ["casey@example.test"]),
  card(9, "Project team", [], [{ id: 1 }, { id: 2 }, { id: 3 }]),
];
const bridge = { getContact: async (id) => cards.find((c) => c.id === id) };

test("rows: groups, contacts and the directory's people and lists", () => {
  assert.deepEqual(groupRows([{ id: 9, name: "Project team", members: 1 }])[0], {
    key: "g9",
    kind: "group",
    name: "Project team",
    detail: "Contact group · 1 member",
    id: 9,
  });
  assert.equal(contactRows([{ id: 1, name: "Avery", given: "", surname: "", subtitle: "Lead" }])[0].key, "c1");
  const rows = directoryRows([
    { id: "a", kind: "individual", name: "Sam Directory", email: "sam@example.test", description: "Finance" },
    { id: "g", kind: "group", name: "Sales team", email: "sales@example.test", description: null },
    { id: "r", kind: "location", name: "Room B", email: "room@example.test", description: null },
    { id: "n", kind: "individual", name: "No address", email: null, description: null },
  ]);
  assert.deepEqual(rows.map((r) => [r.kind, r.name]), [["person", "Sam Directory"], ["list", "Sales team"]]);
  assert.equal(rows[1].detail, "sales@example.test · Distribution list");
});

test("search needs every word, in name or detail", () => {
  const rows = directoryRows([
    { id: "a", kind: "individual", name: "Sam Directory", email: "sam@example.test", description: "Finance" },
    { id: "b", kind: "individual", name: "Sasha Other", email: "sasha@example.test", description: "Sales" },
  ]);
  assert.equal(filterRows(rows, "").length, 2);
  assert.deepEqual(filterRows(rows, "sam fin").map((r) => r.name), ["Sam Directory"]);
  assert.deepEqual(filterRows(rows, "SALES").map((r) => r.name), ["Sasha Other"]);
  assert.equal(filterRows(rows, "zzz").length, 0);
});

test("a range runs either way and stays inside the shown rows", () => {
  const order = ["a", "b", "c", "d"];
  assert.deepEqual(rangeKeys(order, "b", "d"), ["b", "c", "d"]);
  assert.deepEqual(rangeKeys(order, "c", "a"), ["a", "b", "c"]);
  assert.deepEqual(rangeKeys(order, "zz", "c"), ["c"]);
});

test("a contact adds its first valid address; one without any adds nothing", async () => {
  const one = await resolveRow(bridge, { key: "c1", kind: "contact", name: "Avery Example", detail: "", id: 1 });
  assert.deepEqual(one, { recipients: [{ name: "Avery Example", email: "avery@example.test", valid: true }], skipped: 0 });
  const none = await resolveRow(bridge, { key: "c2", kind: "contact", name: "Dana Test", detail: "", id: 2 });
  assert.deepEqual(none, { recipients: [], skipped: 1 });
});

test("a group adds its members' addresses and counts those without one", async () => {
  const r = await resolveRow(bridge, { key: "g9", kind: "group", name: "Project team", detail: "", id: 9 });
  assert.deepEqual(r.recipients.map((x) => x.email), ["avery@example.test", "casey@example.test"]);
  assert.equal(r.skipped, 1);
});

test("a directory list is one recipient and is not expanded", async () => {
  const r = await resolveRow(bridge, { key: "d:g", kind: "list", name: "Sales team", detail: "", email: "sales@example.test" });
  assert.deepEqual(r, { recipients: [{ name: "Sales team", email: "sales@example.test", valid: true }], skipped: 0 });
});

test("a box keeps its order and skips addresses it has, ignoring case", () => {
  const box = [{ name: "A", email: "a@example.test", valid: true }];
  const next = addToBox(box, [
    { name: null, email: "A@example.test", valid: true },
    { name: "B", email: "b@example.test", valid: true },
  ]);
  assert.deepEqual(next.map((r) => r.email), ["a@example.test", "b@example.test"]);
});

test("Cmd/Ctrl+Shift+B is the address book and clashes with nothing", () => {
  const key = (mac, init) => shortcutFor({ key: "b", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...init }, mac);
  assert.equal(key(true, { metaKey: true, shiftKey: true }), "addressBook");
  assert.equal(key(false, { ctrlKey: true, shiftKey: true }), "addressBook");
  assert.equal(key(false, { ctrlKey: true }), null);
  assert.equal(shortcutLabel("addressBook", true), "⌘⇧B");
  assert.equal(shortcutLabel("addressBook", false), "Ctrl+Shift+B");
  assert.ok(SHORTCUTS.some((s) => s.action === "addressBook"));
});
