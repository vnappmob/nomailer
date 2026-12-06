// Unit tests for the original in the body of a reply or forward (card ux-91). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { EDIT_ORIGINAL, FRAME_NOTE, freshNodes, startsWithOriginal } from "../src/lib/quoteBlock.ts";

test("a body the core started with the original's block is fresh", () => {
  assert.equal(startsWithOriginal("<hr><p><strong>From:</strong> Lan</p><p>Hi</p>"), true);
  assert.equal(startsWithOriginal("  <HR/><p>x</p>"), true);
  assert.equal(startsWithOriginal("<hr class=\"x\"><p>x</p>"), true);
});

test("a body the user wrote in is not fresh", () => {
  assert.equal(startsWithOriginal("<p></p><hr><p><strong>From:</strong> Lan</p>"), false);
  assert.equal(startsWithOriginal("<p>Thanks</p>"), false);
  assert.equal(startsWithOriginal(""), false);
  assert.equal(startsWithOriginal("<hrx>"), false);
});

test("a fresh reply opens with an empty line, the signature, then the original", () => {
  const sig = [{ type: "paragraph", content: [{ type: "text", text: "Minh" }] }];
  const body = [{ type: "horizontalRule" }, { type: "paragraph", content: [{ type: "text", text: "From: Lan" }] }];
  assert.deepEqual(freshNodes(sig, body), [{ type: "paragraph" }, ...sig, ...body]);
  assert.deepEqual(freshNodes([], body), [{ type: "paragraph" }, ...body]);
});

test("a new message keeps one empty line above the signature", () => {
  const sig = [{ type: "paragraph", content: [{ type: "text", text: "Minh" }] }];
  assert.deepEqual(freshNodes(sig, [{ type: "paragraph" }]), [{ type: "paragraph" }, ...sig]);
  assert.deepEqual(freshNodes(sig, []), [{ type: "paragraph" }, ...sig]);
});

test("the texts follow the approved screens", () => {
  assert.equal(EDIT_ORIGINAL.title, "Edit the original message?");
  assert.equal(EDIT_ORIGINAL.action, "Edit original");
  assert.match(EDIT_ORIGINAL.text, /You can't switch back\.$/);
  assert.match(FRAME_NOTE, /^The original keeps its layout/);
});
