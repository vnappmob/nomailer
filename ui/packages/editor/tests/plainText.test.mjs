// Unit tests for plain text in the composer (card ux-97, D96). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { cleanPlainContent, lossLines, needsPlainCleanup, pictureFile, plainLosses, toPlainText } from "../src/plainText.ts";

const t = (text, marks) => (marks ? { type: "text", text, marks } : { type: "text", text });
const p = (...content) => ({ type: "paragraph", content });
const bold = [{ type: "bold" }];
const link = (href) => [{ type: "link", attrs: { href } }];
const cell = (text, type = "tableCell") => ({ type, content: [p(t(text))] });
const row = (...cells) => ({ type: "tableRow", content: cells });

const message = [
  p(t("Hi Lan, hi Duc,")),
  { type: "paragraph" },
  p(t("Here are the "), t("numbers", bold), t(".")),
  { type: "table", content: [row(cell("Item", "tableHeader"), cell("2026", "tableHeader")), row(cell("Packing material"), cell("42,000,000"))] },
  p(t("The full quote is on the "), t("supplier ", link("https://portal.example.test/prices")), t("portal", link("https://portal.example.test/prices")), t(".")),
  p(t("Minh Tran")),
  p(t("Operations"), { type: "hardBreak" }, t("minh.tran@example.test", link("mailto:minh.tran@example.test"))),
];

test("switching keeps the text, one row per line, links with their address and the signature after dash dash space", () => {
  const { lines, pictures } = toPlainText(message, { from: 5, to: 7 });
  assert.deepEqual(lines, [
    "Hi Lan, hi Duc,",
    "",
    "Here are the numbers.",
    "",
    "Item | 2026",
    "Packing material | 42,000,000",
    "",
    "The full quote is on the supplier portal <https://portal.example.test/prices>.",
    "",
    "-- ",
    "Minh Tran",
    "Operations",
    "minh.tran@example.test",
  ]);
  assert.deepEqual(pictures, []);
});

test("empty cells at the end of a row and empty rows leave nothing", () => {
  const { lines } = toPlainText([{ type: "table", content: [row(cell("a"), cell(""), cell("c"), cell("")), row(cell(""), cell(""))] }]);
  assert.deepEqual(lines, ["a |  | c"]);
});

test("lists, quotes and the original's rule become lines", () => {
  const { lines } = toPlainText([
    { type: "bulletList", content: [{ type: "listItem", content: [p(t("one"))] }, { type: "listItem", content: [p(t("two"))] }] },
    { type: "orderedList", attrs: { start: 3 }, content: [{ type: "listItem", content: [p(t("three"))] }] },
    { type: "horizontalRule" },
    { type: "blockquote", content: [p(t("earlier"))] },
  ]);
  assert.deepEqual(lines, ["- one", "- two", "", "3. three", "", "________________________________", "", "> earlier"]);
});

test("pictures leave the text and are listed", () => {
  const img = { type: "image", attrs: { src: "data:image/png;base64,iVBORw==", alt: "Chart" } };
  const { lines, pictures } = toPlainText([p(t("See "), img, t(" here")), img]);
  assert.deepEqual(lines, ["See  here"]);
  assert.equal(pictures.length, 2);
  const file = pictureFile(pictures[0], 1);
  assert.equal(file.name, "Chart.png");
  assert.deepEqual([...file.data.slice(0, 4)], [0x89, 0x50, 0x4e, 0x47]);
  assert.equal(pictureFile({ src: "https://example.test/x.png", alt: null }, 1), null);
  assert.equal(pictureFile({ src: "data:image/png;base64,AA==", alt: null }, 3).name, "Picture 3.png");
});

test("the confirmation lists only what is lost", () => {
  const losses = plainLosses(message);
  assert.deepEqual(losses, { formatting: true, tables: 1, links: 2, pictures: 0, remotePictures: 0 });
  assert.deepEqual(lossLines(losses), [
    "bold, colours, fonts and sizes",
    "1 table (its text is kept, one row per line)",
    "links (the address is kept after the text)",
  ]);
  assert.deepEqual(lossLines(plainLosses([p(t("plain"))])), []);
});

test("a body in plain text is cleaned after a paste without adding empty lines", () => {
  const plain = [p(t("a")), { type: "paragraph" }, p(t("b"))];
  assert.equal(needsPlainCleanup(plain), false);
  const pasted = [p(t("a")), p(t("bold", bold)), { type: "bulletList", content: [{ type: "listItem", content: [p(t("x"))] }] }, { type: "paragraph" }];
  assert.equal(needsPlainCleanup(pasted), true);
  assert.deepEqual(cleanPlainContent(pasted).lines, ["a", "bold", "- x", ""]);
  assert.deepEqual(cleanPlainContent([p(t("one"), { type: "hardBreak" }, t("two"))]).lines, ["one", "two"]);
});

// Card ux-134 (D115): a remote picture of the original has no bytes to attach.
test("a remote picture of the original is not attached and the confirmation says it goes", () => {
  const body = [p(t("Hi"), { type: "image", attrs: { src: null, original: "https://img.example.test/a.png", alt: "Logo" } })];
  assert.deepEqual(toPlainText(body), { lines: ["Hi"], pictures: [] });
  assert.deepEqual(lossLines(plainLosses(body)), ["1 linked picture of the original"]);
});
