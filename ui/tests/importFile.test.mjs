import assert from "node:assert/strict";
import { test } from "node:test";
import { fieldOfColumn, setColumnField, unmatchedColumns, resultText } from "../src/lib/importFile.ts";

const mapping = [
  { field: "given", column: 0 },
  { field: "surname", column: 1 },
  { field: "email1", column: null },
];

test("a column fills one field and a field takes one column", () => {
  const next = setColumnField(mapping, 2, "given");
  assert.equal(fieldOfColumn(next, 2), "given");
  assert.equal(fieldOfColumn(next, 0), null);
  const moved = setColumnField(mapping, 1, "email1");
  assert.equal(fieldOfColumn(moved, 1), "email1");
  assert.equal(moved.find((m) => m.field === "surname").column, null);
});

test("choosing no field clears the column", () => {
  const next = setColumnField(mapping, 0, null);
  assert.equal(fieldOfColumn(next, 0), null);
  assert.deepEqual(unmatchedColumns(["a", "b", "c"], next), [0, 2]);
});

test("the result sentence names what happened", () => {
  assert.equal(
    resultText("contacts", { created: 41, existing: 1, failed: 0, skipped: 0, unreadable: 2 }),
    "41 contacts imported, 1 already there, 2 could not be read.",
  );
  assert.equal(
    resultText("calendar", { created: 1, existing: 0, failed: 0, skipped: 3, unreadable: 0 }),
    "1 event imported, 3 skipped.",
  );
});
