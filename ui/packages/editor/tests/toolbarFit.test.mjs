// Unit tests for the composer toolbar's overflow into More (card ux-94, D93).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { FOLD_ORDER, foldedGroups, moreSections, toolbarWidth } from "../src/toolbarFit.ts";

const none = new Set();
const all = new Set(FOLD_ORDER);

test("the whole bar fits the composer window's default 820 px", () => {
  assert.ok(toolbarWidth(none, false) <= 820);
  assert.deepEqual([...foldedGroups(820, false)], []);
  // In a table the Table button is added and still fits.
  assert.deepEqual([...foldedGroups(820, true)], []);
});

test("at the window's minimum 560 px the insert group, the table and the styles are in More", () => {
  assert.deepEqual([...foldedGroups(560, false)], ["insert", "table", "styles"]);
  assert.ok(toolbarWidth(all, false) <= 560);
  assert.ok(toolbarWidth(all, true) <= 560);
});

test("groups leave one at a time in the order of the design", () => {
  const full = toolbarWidth(none, false);
  const noInsert = toolbarWidth(new Set(["insert"]), false);
  const noTable = toolbarWidth(new Set(["insert", "table"]), false);
  assert.ok(full > noInsert && noInsert > noTable && noTable > toolbarWidth(all, false));
  assert.deepEqual([...foldedGroups(full - 1, false)], ["insert"]);
  assert.deepEqual([...foldedGroups(noInsert, false)], ["insert"]);
  assert.deepEqual([...foldedGroups(noInsert - 1, false)], ["insert", "table"]);
  assert.deepEqual([...foldedGroups(noTable - 1, false)], ["insert", "table", "styles"]);
  // Narrower than everything that stays: nothing more can leave.
  assert.deepEqual([...foldedGroups(100, false)], ["insert", "table", "styles"]);
});

test("the cursor in a table makes the bar wider by the Table button", () => {
  assert.equal(toolbarWidth(none, true) - toolbarWidth(none, false), 36 + 2);
  // Once the table group is in More it no longer counts.
  assert.equal(toolbarWidth(new Set(["table"]), true), toolbarWidth(new Set(["table"]), false));
});

test("More holds its own items, and moved groups in the order of the bar", () => {
  assert.deepEqual(moreSections(none, false), [
    ["strike", "clear", "painter"],
    ["outdent", "indent"],
    ["hr", "emoji"],
    ["find", "replace", "wordCount"],
    ["plainText"],
  ]);
  assert.deepEqual(moreSections(all, false), [
    ["styles", "font", "size"],
    ["strike", "clear", "painter"],
    ["outdent", "indent"],
    ["insertTable", "hr", "emoji"],
    ["template", "quickText", "signature"],
    ["find", "replace", "wordCount"],
    ["plainText"],
  ]);
  assert.deepEqual(moreSections(all, true)[3], ["insertTable", "tableMenu", "hr", "emoji"]);
  assert.deepEqual(moreSections(new Set(["insert"]), true).at(-3), ["template", "quickText", "signature"]);
});
