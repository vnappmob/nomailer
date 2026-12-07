// Unit tests for Find and Replace and Word count (card ux-97, D96). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { countParagraphs, findInText, matchLabel, stepMatch } from "../src/findText.ts";

const any = { matchCase: false, wholeWords: false };

test("find ignores case unless Aa is on", () => {
  const text = "Delivery goes up; the delivery schedule. DELIVERY";
  assert.deepEqual(findInText(text, "delivery", any), [[0, 8], [22, 30], [41, 49]]);
  assert.deepEqual(findInText(text, "delivery", { ...any, matchCase: true }), [[22, 30]]);
});

test("whole words skip matches inside a word", () => {
  const text = "deliveries and delivery, re-delivery";
  assert.deepEqual(findInText(text, "delivery", any), [[15, 23], [28, 36]]);
  assert.deepEqual(findInText("deliveries", "deliver", { ...any, wholeWords: true }), []);
  assert.deepEqual(findInText("a delivery.", "delivery", { ...any, wholeWords: true }), [[2, 10]]);
  assert.deepEqual(findInText("Đơn hàng", "hàng", { ...any, wholeWords: true }), [[4, 8]]);
  assert.deepEqual(findInText("hànghóa", "hàng", { ...any, wholeWords: true }), []);
});

test("matches do not overlap and an empty query finds nothing", () => {
  assert.deepEqual(findInText("aaaa", "aa", any), [[0, 2], [2, 4]]);
  assert.deepEqual(findInText("abc", "", any), []);
});

test("the count reads as in the screens and steps go round", () => {
  assert.equal(matchLabel(1, 5, "delivery"), "2 of 5");
  assert.equal(matchLabel(0, 0, "x"), "No results");
  assert.equal(matchLabel(0, 0, ""), "");
  assert.equal(stepMatch(4, 5, 1), 0);
  assert.equal(stepMatch(0, 5, -1), 4);
  assert.equal(stepMatch(0, 0, 1), 0);
});

test("word count counts words, characters and paragraphs with text", () => {
  const n = countParagraphs(["Hi Lan, hi Duc,", "", "Here are the numbers."]);
  assert.deepEqual(n, { words: 8, charactersNoSpaces: 30, characters: 36, paragraphs: 2 });
});

test("word count without a segmenter falls back to letters and digits", () => {
  const n = countParagraphs(["Q4 vendor review: 42,000,000 dong", "don't stop"], null);
  assert.equal(n.words, 7);
  assert.equal(n.paragraphs, 2);
});

test("accented letters are one character each", () => {
  const n = countParagraphs(["Đơn hàng"]);
  assert.equal(n.characters, 8);
  assert.equal(n.charactersNoSpaces, 7);
  assert.equal(n.words, 2);
});
