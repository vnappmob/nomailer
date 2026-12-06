// Unit tests for card ux-96: when Discard asks, the Signature menu, and which
// attachments can go into the body; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  canShowInMessage,
  currentChoice,
  needsDiscardConfirm,
  pictureTypeOf,
  runRange,
  signatureMenu,
  typedBody,
} from "../src/lib/composerExtras.ts";

const p = (text) => ({ type: "paragraph", content: text ? [{ type: "text", text }] : [] });
const sig = [p("Minh Tran"), p("Warehouse team")];
const snap = (o = {}) => ({ to: "", cc: "", bcc: "", subject: "", attachments: 0, body: [p(""), ...sig], ...o });

test("an untouched new draft with its signature does not ask", () => {
  const initial = snap();
  assert.equal(needsDiscardConfirm({ fresh: true, initial, now: snap(), initialSignature: sig, signature: sig }), false);
});

test("typed text, a recipient, a subject or an attachment make a new draft ask", () => {
  const base = { fresh: true, initial: snap(), initialSignature: sig, signature: sig };
  assert.equal(needsDiscardConfirm({ ...base, now: snap({ body: [p("Hi"), ...sig] }) }), true);
  assert.equal(needsDiscardConfirm({ ...base, now: snap({ to: "lan@example.test" }) }), true);
  assert.equal(needsDiscardConfirm({ ...base, now: snap({ subject: "Plan" }) }), true);
  assert.equal(needsDiscardConfirm({ ...base, now: snap({ attachments: 1 }) }), true);
});

test("a reply as it opened does not ask: recipients, subject, original and signature are not the user's", () => {
  const original = [{ type: "horizontalRule" }, p("From: Lan")];
  const initial = snap({ to: "lan@example.test", subject: "Re: Plan", body: [p(""), ...sig, ...original], attachments: 2 });
  const same = { ...initial };
  assert.equal(needsDiscardConfirm({ fresh: true, initial, now: same, initialSignature: sig, signature: sig }), false);
  // A signature picked from the menu is not the user's text either.
  const other = [p("Sales team")];
  const swapped = { ...initial, body: [p(""), ...other, ...original] };
  assert.equal(needsDiscardConfirm({ fresh: true, initial, now: swapped, initialSignature: sig, signature: other }), false);
  const typed = { ...initial, body: [p("Thanks"), ...sig, ...original] };
  assert.equal(needsDiscardConfirm({ fresh: true, initial, now: typed, initialSignature: sig, signature: sig }), true);
});

test("a draft saved earlier asks as soon as it holds anything", () => {
  const now = snap({ subject: "Plan" });
  assert.equal(needsDiscardConfirm({ fresh: false, initial: now, now, initialSignature: null, signature: null }), true);
  const empty = snap({ body: [p("")] });
  assert.equal(needsDiscardConfirm({ fresh: false, initial: empty, now: empty, initialSignature: null, signature: null }), false);
});

test("typedBody removes the signature run and empty lines", () => {
  assert.deepEqual(typedBody([p("Hi"), p(""), ...sig], sig), [p("Hi")]);
  assert.deepEqual(typedBody([p("Hi"), ...sig], null), [p("Hi"), ...sig]);
});

const identity = (id, email, html, reply = null, name = null) => ({ id, name, email, htmlSignature: html, replySignature: reply });
const groups = [
  { accountId: 1, accountName: "A", identities: [identity(1, "minh@example.test", "<p>New</p>", { mode: "own", html: "<p>Reply</p>" }), identity(2, "sales@example.test", "<p>Sales</p>", null, "Harbor Sales"), identity(3, "none@example.test", "")] },
];

test("the menu lists the sending address's two signatures, other addresses that have one, and None", () => {
  const menu = signatureMenu(groups, 1, false);
  assert.equal(menu.address, "minh@example.test");
  assert.deepEqual(menu.own.map((c) => [c.key, c.html, c.disabled]), [["new", "<p>New</p>", false], ["reply", "<p>Reply</p>", false]]);
  assert.deepEqual(menu.others.map((c) => [c.key, c.label]), [["identity:2", "Harbor Sales"]]);
  assert.equal(menu.none.html, "");
});

test("a choice with no signature is disabled", () => {
  const menu = signatureMenu(groups, 3, false);
  assert.deepEqual(menu.own.map((c) => c.disabled), [true, true]);
});

test("the check mark follows the pick, else the kind of message, else None", () => {
  assert.equal(currentChoice(null, false, true), "new");
  assert.equal(currentChoice(null, true, true), "reply");
  assert.equal(currentChoice("identity:2", true, true), "identity:2");
  assert.equal(currentChoice("identity:2", true, false), "none");
});

test("a run of top-level nodes is located by the sizes of the nodes before it", () => {
  assert.deepEqual(runRange([4, 10, 6, 8], 1, 2), { from: 4, to: 20 });
  assert.deepEqual(runRange([4], 0, 0), { from: 0, to: 0 });
});

test("only PNG, JPEG, GIF and WebP pictures can be shown in the message", () => {
  assert.equal(canShowInMessage("image/png", "a.png"), true);
  assert.equal(canShowInMessage("image/svg+xml", "a.svg"), false);
  assert.equal(canShowInMessage("application/octet-stream", "scan.JPG"), true);
  assert.equal(canShowInMessage("application/pdf", "a.pdf"), false);
  assert.equal(pictureTypeOf("application/octet-stream", "a.webp"), "image/webp");
  assert.equal(pictureTypeOf("image/gif", "x"), "image/gif");
});
