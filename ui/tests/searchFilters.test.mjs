// Unit tests for search filters and highlighting; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { dateRange, filtersActive, highlight, searchWords } from "../src/lib/searchFilters.ts";

const noon = new Date(2026, 10, 21, 12, 0, 0); // 21 November 2026, local time
const at = (y, m, d) => Math.floor(new Date(y, m - 1, d).getTime() / 1000);

test("presets start at local midnight and count today", () => {
  assert.deepEqual(dateRange("any", noon), { after: null, before: null });
  assert.deepEqual(dateRange("today", noon), { after: at(2026, 11, 21), before: null });
  assert.equal(dateRange("week", noon).after, at(2026, 11, 15));
  assert.equal(dateRange("month", noon).after, at(2026, 10, 23));
  assert.equal(dateRange("year", noon).after, at(2025, 11, 22));
});

test("a custom range includes its last day; a blank or bad end stays open", () => {
  assert.deepEqual(dateRange("custom", noon, "2026-11-01", "2026-11-05"), { after: at(2026, 11, 1), before: at(2026, 11, 6) });
  assert.deepEqual(dateRange("custom", noon, "2026-11-01", ""), { after: at(2026, 11, 1), before: null });
  assert.deepEqual(dateRange("custom", noon, "", "tomorrow"), { after: null, before: null });
});

test("filters are active when any field narrows the search", () => {
  assert.equal(filtersActive(undefined), false);
  assert.equal(filtersActive({}), false);
  assert.equal(filtersActive({ mailboxId: null, from: "  ", hasAttachment: false, unread: false, after: null, before: null }), false);
  assert.equal(filtersActive({ unread: true }), true);
  assert.equal(filtersActive({ mailboxId: 3 }), true);
  assert.equal(filtersActive({ from: "lan" }), true);
  assert.equal(filtersActive({ before: 0 }), true);
});

test("search words follow the index: runs of letters and digits, folded", () => {
  assert.deepEqual(searchWords("  Ware-HOUSE  - * Nguyễn "), ["ware", "house", "nguyen"]);
  assert.deepEqual(searchWords("a ".repeat(20)).length, 10);
});

test("words that start with a search word are marked, case and accents ignored", () => {
  const parts = highlight("Re: Warehouse move timeline", ["warehouse", "mov"]);
  assert.deepEqual(parts, [
    { text: "Re: ", match: false },
    { text: "Warehouse", match: true },
    { text: " ", match: false },
    { text: "move", match: true },
    { text: " timeline", match: false },
  ]);
  assert.deepEqual(highlight("Nguyễn Văn An", ["nguyen"]), [
    { text: "Nguyễn", match: true },
    { text: " Văn An", match: false },
  ]);
});

test("nothing to match gives one plain part, and the parts rebuild the text", () => {
  assert.deepEqual(highlight("Hello", []), [{ text: "Hello", match: false }]);
  assert.deepEqual(highlight("", ["a"]), [{ text: "", match: false }]);
  const text = "a<b> & c, d-e";
  assert.equal(highlight(text, ["c", "d"]).map((p) => p.text).join(""), text);
});

test("đ is matched and marked like d, in either direction", () => {
  assert.deepEqual(searchWords("Đồng ĐÀ"), ["dong", "da"]);
  assert.deepEqual(highlight("Hợp đồng", searchWords("dong")), [
    { text: "Hợp ", match: false },
    { text: "đồng", match: true },
  ]);
  assert.deepEqual(highlight("Dong Nai", searchWords("đồng")), [
    { text: "Dong", match: true },
    { text: " Nai", match: false },
  ]);
});
