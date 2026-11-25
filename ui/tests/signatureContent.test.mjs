// Unit tests for signatures with pictures (card p2-sig-01); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  MAX_INLINE_IMAGE_BYTES,
  MAX_SIGNATURE_IMAGES_BYTES,
  base64Bytes,
  dataUrl,
  decodeHtmlFile,
  imageTypeOf,
  importOutlookSignature,
  pictureProblem,
  pictureSizes,
  replyModeOf,
  replySignature,
  signatureFor,
} from "../src/lib/signatureContent.ts";

const PIXEL = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

function identity(fields = {}) {
  return { id: 1, name: null, email: "a@example.test", htmlSignature: "<p>Full</p>", replySignature: null, ...fields };
}

test("base64 sizes are counted without decoding", () => {
  assert.equal(base64Bytes("AAAA"), 3);
  assert.equal(base64Bytes("AAA="), 2);
  assert.equal(base64Bytes("AA=="), 1);
  assert.equal(base64Bytes("AAAA\nAAAA"), 6);
  assert.deepEqual(pictureSizes(`<img src="${PIXEL}"><img src="${PIXEL}">`), [70, 70]);
  assert.deepEqual(pictureSizes('<img src="https://example.test/a.png">'), []);
});

test("data URLs round-trip the bytes", () => {
  const bytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0, 255]);
  const url = dataUrl("IMAGE/PNG", bytes);
  assert.equal(url, "data:image/png;base64,iVBORwD/");
  assert.deepEqual(pictureSizes(`<img src="${url}">`), [6]);
  // Large inputs are encoded in chunks without overflowing the call stack.
  const big = new Uint8Array(200_000).fill(7);
  assert.equal(base64Bytes(dataUrl("image/png", big).split(",")[1]), 200_000);
});

test("picture problems: type, one picture, all pictures", () => {
  assert.equal(pictureProblem("", "image/png", 1000), null);
  assert.match(pictureProblem("", "image/svg+xml", 10), /PNG, JPEG, GIF and WebP/);
  assert.match(pictureProblem("", "image/png", MAX_INLINE_IMAGE_BYTES + 1), /smaller picture/);
  const half = dataUrl("image/png", new Uint8Array(MAX_SIGNATURE_IMAGES_BYTES / 2));
  const html = `<img src="${half}"><img src="${dataUrl("image/png", new Uint8Array(200 * 1024))}">`;
  assert.match(pictureProblem(html, "image/jpeg", 100 * 1024), /smaller picture/);
  assert.equal(pictureProblem(html, "image/jpeg", 10 * 1024), null);
});

test("picture types come from the file name when the browser gives none", () => {
  assert.equal(imageTypeOf("logo.PNG", ""), "image/png");
  assert.equal(imageTypeOf("photo.jpeg", ""), "image/jpeg");
  assert.equal(imageTypeOf("x.bmp", ""), "");
  assert.equal(imageTypeOf("x", "image/GIF"), "image/gif");
});

test("an HTML file is read with the charset it declares", () => {
  const cp1252 = new Uint8Array([
    ...new TextEncoder().encode('<meta http-equiv=Content-Type content="text/html; charset=windows-1252"><p>Caf'),
    0xe9,
    ...new TextEncoder().encode("</p>"),
  ]);
  assert.match(decodeHtmlFile(cp1252), /<p>Café<\/p>/);
  assert.equal(decodeHtmlFile(new TextEncoder().encode("<p>Bình</p>")), "<p>Bình</p>");
  const unknown = new TextEncoder().encode('<meta charset="x-nothing"><p>Bình</p>');
  assert.match(decodeHtmlFile(unknown), /Bình/);
});

test("an Outlook signature gets its chosen pictures and loses everything remote", () => {
  const file = `<html xmlns:v="urn:schemas-microsoft-com:vml"><head><style>p.MsoNormal{margin:0}</style>
<!--[if gte mso 9]><xml><o:shapedefaults/></xml><![endif]--></head>
<body lang=EN-GB><div class=WordSection1>
<p class=MsoNormal><b><span style='color:#C00000'>Minh Tran</span></b><o:p></o:p></p>
<p class=MsoNormal><![if !vml]><img width=96 height=32 src="Full_files/image001.png" alt="Harbor Supplies" v:shapes="Picture_x0020_1"><![endif]>
<v:shape id="Picture_x0020_1"><v:imagedata src="Full_files/image001.png"/></v:shape>
<img src="https://tracker.example.test/pixel.gif"><img src='Full_files/image%20two.jpg'>
<img src=Full_files\\missing.png></p>
<script>alert(1)</script></div></body></html>`;
  const pictures = new Map([
    ["image001.png", PIXEL],
    ["image two.jpg", PIXEL.replace("image/png", "image/jpeg")],
  ]);
  const result = importOutlookSignature(file, pictures);
  assert.equal(result.remote, 1);
  assert.equal(result.missing, 1);
  assert.ok(!result.html.includes("tracker"), result.html);
  assert.ok(!result.html.includes("script") && !result.html.includes("alert"));
  assert.ok(!result.html.includes("v:") && !result.html.includes("o:p") && !result.html.includes("<style"));
  assert.ok(result.html.includes(`<img src="${PIXEL}" alt="Harbor Supplies" width="96" height="32">`), result.html);
  assert.ok(result.html.includes("data:image/jpeg;base64,"));
  assert.ok(result.html.includes("Minh Tran"));
  assert.equal(result.html.match(/<img/g)?.length, 2);
});

test("an imported data picture is kept, a data URL of another kind is not", () => {
  const result = importOutlookSignature(`<p><img src="${PIXEL}"><img src="data:text/html;base64,PGI+"></p>`, new Map());
  assert.equal(result.html, `<p><img src="${PIXEL}"></p>`);
  assert.equal(result.remote, 1);
});

test("the reply choice and the signature a draft gets", () => {
  const plain = identity();
  assert.equal(replyModeOf(plain, false), "same");
  assert.equal(replyModeOf(plain, true), "none", "the old 'new messages only' setting");
  assert.equal(signatureFor(plain, false, true), "<p>Full</p>");
  assert.equal(signatureFor(plain, true, false), "<p>Full</p>");
  assert.equal(signatureFor(plain, true, true), "");
  const own = identity({ replySignature: { mode: "own", html: "<p>Short</p>" } });
  assert.equal(replyModeOf(own, true), "own", "a saved choice wins over the old setting");
  assert.equal(signatureFor(own, true, true), "<p>Short</p>");
  assert.equal(signatureFor(own, false, true), "<p>Full</p>");
  const none = identity({ replySignature: { mode: "none", html: "" } });
  assert.equal(signatureFor(none, true, false), "");
  assert.equal(signatureFor(undefined, false, false), "");
  assert.deepEqual(replySignature("same", "<p>x</p>"), { mode: "same", html: "" });
  assert.deepEqual(replySignature("own", "<p>x</p>"), { mode: "own", html: "<p>x</p>" });
});
