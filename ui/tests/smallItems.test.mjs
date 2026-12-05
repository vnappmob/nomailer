// Unit tests for card p4-22 (text zoom, the missing-attachment warning,
// attachment preview kinds, contact photo sizes, event files); run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { parseZoom, withZoom, zoomKey, zoomStep, ZOOM_STEPS } from "../src/lib/textZoom.ts";
import { fold, mentionsAttachment, newText, shouldWarn } from "../src/lib/attachReminder.ts";
import { imageType, neighbour, previewKind, previewText, MAX_TEXT_BYTES } from "../src/lib/preview.ts";
import { encodedType, fitWithin } from "../src/lib/photo.ts";
import { fileProblem, limitText, toBase64 } from "../src/lib/eventFiles.ts";

const key = (k, mods = {}) => ({ key: k, metaKey: false, ctrlKey: false, altKey: false, ...mods });

test("zoom steps up, down and back, and stays within 80 and 200", () => {
  assert.equal(zoomStep(100, 1), 110);
  assert.equal(zoomStep(100, -1), 90);
  assert.equal(zoomStep(80, -1), 80);
  assert.equal(zoomStep(200, 1), 200);
  assert.equal(zoomStep(150, 0), 100);
  assert.equal(zoomStep(135, 1), 110, "an unknown value counts as 100");
  assert.equal(ZOOM_STEPS[0], 80);
  assert.equal(parseZoom("120"), 120);
  assert.equal(parseZoom("125"), 100);
  assert.equal(parseZoom(null), 100);
});

test("Cmd or Ctrl with + = - _ 0 are zoom keys; Alt or no modifier is not", () => {
  assert.equal(zoomKey(key("+", { metaKey: true })), 1);
  assert.equal(zoomKey(key("=", { ctrlKey: true })), 1);
  assert.equal(zoomKey(key("-", { metaKey: true })), -1);
  assert.equal(zoomKey(key("0", { ctrlKey: true })), 0);
  assert.equal(zoomKey(key("+")), null);
  // On a Mac Control is not the zoom modifier: Ctrl+= and Ctrl+0 are follow-up keys (ux-22).
  assert.equal(zoomKey(key("=", { ctrlKey: true }), true), null);
  assert.equal(zoomKey(key("0", { ctrlKey: true }), true), null);
  assert.equal(zoomKey(key("0", { metaKey: true }), true), 0);
  assert.equal(zoomKey(key("+", { metaKey: true, altKey: true })), null);
  assert.equal(zoomKey(key("r", { metaKey: true })), null);
});

test("the zoom goes into the message document after its own style", () => {
  const doc = "<!doctype html><html><head><style>body{}</style></head><body>Hi</body></html>";
  assert.equal(withZoom(doc, 100), doc);
  const zoomed = withZoom(doc, 120);
  assert.ok(zoomed.includes("<style>body{}</style><style>html{zoom:1.2}</style></head>"));
  assert.equal(withZoom("<p>x</p>", 150), "<style>html{zoom:1.5}</style><p>x</p>");
  assert.equal(withZoom(doc, 123), doc, "only the offered steps");
});

test("attachment words are found in English and Vietnamese, with or without diacritics", () => {
  for (const text of [
    "Please see the attached report.",
    "I have ATTACHED it",
    "The attachment is below",
    "Find enclosed the contract",
    "Em gửi anh file đính kèm nhé",
    "Tài liệu kèm theo",
    "em gui anh file dinh kem",
    "Xem tệp\nđính kèm",
  ]) {
    assert.ok(mentionsAttachment(text), text);
  }
  for (const text of ["We attacked the problem", "The detachment left", "Kèm cặp", "nothing here", "reattachable"]) {
    assert.ok(!mentionsAttachment(text), text);
  }
  assert.equal(fold("Đính Kèm"), "dinh kem");
});

test("quoted lines do not count, and a reply's subject is not checked", () => {
  assert.equal(newText("Thanks!\n> see the attached file\n>> attached"), "Thanks!");
  assert.ok(!mentionsAttachment("Thanks!\n> see the attached file"));
  assert.ok(shouldWarn({ body: "", subject: "Report attached", isReply: false, attachments: 0 }));
  assert.ok(!shouldWarn({ body: "", subject: "Re: Report attached", isReply: true, attachments: 0 }));
  assert.ok(!shouldWarn({ body: "See attached", subject: "", isReply: false, attachments: 1 }));
  assert.ok(shouldWarn({ body: "See attached", subject: "", isReply: true, attachments: 0 }));
});

test("preview kinds: images, PDF and text; never HTML", () => {
  assert.equal(previewKind("a.png", "image/png"), "image");
  assert.equal(previewKind("logo.svg", "image/svg+xml"), "image");
  assert.equal(previewKind("a.pdf", "application/pdf"), "pdf");
  assert.equal(previewKind("a.csv", "text/csv"), "text");
  assert.equal(previewKind("notes.txt", "text/plain; charset=utf-8"), "text");
  assert.equal(previewKind("page.html", "text/html"), null);
  assert.equal(previewKind("page.htm", "application/octet-stream"), null);
  assert.equal(previewKind("scan.pdf", "application/octet-stream"), "pdf");
  assert.equal(previewKind("photo.JPG", ""), "image");
  assert.equal(previewKind("report.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"), null);
  assert.equal(previewKind("x.zip", "application/zip"), null);
  assert.equal(imageType("photo.jpg", "application/octet-stream"), "image/jpeg");
});

test("preview text is UTF-8, cut at one megabyte", () => {
  const small = previewText(new TextEncoder().encode("Xin chào"));
  assert.deepEqual(small, { text: "Xin chào", cut: false });
  const big = previewText(new Uint8Array(MAX_TEXT_BYTES + 10).fill(65));
  assert.equal(big.cut, true);
  assert.equal(big.text.length, MAX_TEXT_BYTES);
  assert.equal(neighbour([1, 3, 4], 3, 1), 4);
  assert.equal(neighbour([1, 3, 4], 1, -1), null);
  assert.equal(neighbour([1, 3, 4], 2, 1), null);
});

test("contact photos are scaled to fit 256 pixels, never enlarged", () => {
  assert.deepEqual(fitWithin(1024, 768), { width: 256, height: 192 });
  assert.deepEqual(fitWithin(100, 400), { width: 64, height: 256 });
  assert.deepEqual(fitWithin(120, 80), { width: 120, height: 80 });
  assert.deepEqual(fitWithin(0, 10), { width: 0, height: 0 });
  assert.equal(encodedType("image/png"), "image/png");
  assert.equal(encodedType("image/webp"), "image/jpeg");
});

test("event files are checked and sent in base64", () => {
  assert.equal(toBase64(new TextEncoder().encode("Man")), "TWFu");
  assert.equal(toBase64(new Uint8Array(0)), "");
  const big = new Uint8Array(100_000).fill(1);
  assert.equal(Buffer.from(toBase64(big), "base64").length, 100_000);
  assert.equal(fileProblem("a.txt", 0, 10), "a.txt is empty.");
  assert.equal(limitText(25 * 1024 * 1024), "25 MB");
  assert.equal(limitText(512 * 1024), "512 KB");
  assert.match(fileProblem("a.bin", 30 * 1024 * 1024, 25 * 1024 * 1024), /too large.*25 MB/);
  assert.equal(fileProblem("a.txt", 5, 10), null);
  assert.match(fileProblem("b.bin", 2000, 1000), /limit is 1 KB/);
});
