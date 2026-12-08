import assert from "node:assert/strict";
import { test } from "node:test";
import { createRowText, paneNotes } from "../src/lib/paneNotes.ts";

test("nothing to say: no notes, so no info button", () => {
  const r = paneNotes("calendar", { hidden: [], empty: [] });
  assert.deepEqual(r.notes, []);
  assert.equal(r.accent, false);
});

test("an account with a Create row is named with its host, a hidden one with its server", () => {
  const r = paneNotes("calendar", {
    hidden: [{ id: 3, name: "Harbor Shop" }],
    empty: [{ id: 2, name: "Personal", host: "dav.example.test" }],
  });
  assert.deepEqual(
    r.notes.map((n) => [n.name, n.text, n.hidden]),
    [
      ["Personal", "has no calendars on dav.example.test yet.", false],
      ["Harbor Shop", "has no calendars on its server. It can't create one here.", true],
    ],
  );
  assert.equal(r.label, "About calendars: 2 accounts have none");
});

test("the info button takes the accent colour only while an account is hidden", () => {
  assert.equal(paneNotes("contacts", { hidden: [], empty: [{ id: 2, name: "P", host: "h.test" }] }).accent, false);
  assert.equal(paneNotes("contacts", { hidden: [{ id: 3, name: "S" }], empty: [] }).accent, true);
});

test("address books use their own words, and the label counts one account", () => {
  const r = paneNotes("contacts", { hidden: [{ id: 3, name: "Harbor Shop" }], empty: [] });
  assert.equal(r.notes[0].text, "has no address books on its server. It can't create one here.");
  assert.equal(r.label, "About address books: 1 account has none");
  assert.equal(createRowText("contacts", "dav.example.test"), "No address books on dav.example.test yet.");
  assert.equal(createRowText("calendar", "dav.example.test"), "No calendars on dav.example.test yet.");
});
