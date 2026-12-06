// Unit tests for the default compose font (card ux-93); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_COMPOSE_FONT,
  editorVars,
  fontFor,
  isDefaultFont,
  parseColour,
  parseFamily,
  parseSize,
  SYSTEM_FONT_STACK,
  withDefaultFont,
} from "../src/lib/composeDefaults.ts";
import { commentLabel, commentStart, parseCommentColour } from "../src/lib/commentMark.ts";
import { DEFAULTS, loadPrefs, parseComposeFont, savePref } from "../src/lib/prefs.ts";

const ARIAL = "Arial, Helvetica, sans-serif";
const p = (...content) => ({ type: "paragraph", content });
const t = (text, marks) => (marks ? { type: "text", text, marks } : { type: "text", text });

test("the default is the system font at 11 pt and writes nothing", () => {
  assert.ok(isDefaultFont(DEFAULT_COMPOSE_FONT));
  assert.equal(editorVars(DEFAULT_COMPOSE_FONT), "");
  const doc = [p(t("Hi"))];
  assert.deepEqual(withDefaultFont(doc, DEFAULT_COMPOSE_FONT), doc);
});

test("stored values outside the offered choices fall back to the default", () => {
  assert.equal(parseFamily("Comic Sans"), null);
  assert.equal(parseFamily(ARIAL), ARIAL);
  assert.equal(parseSize("13"), 11);
  assert.equal(parseSize("12"), 12);
  assert.equal(parseColour("#123456"), null);
  assert.equal(parseColour("#c00000"), "#c00000");
  assert.deepEqual(parseComposeFont("not json"), DEFAULT_COMPOSE_FONT);
  assert.deepEqual(parseComposeFont(null), DEFAULT_COMPOSE_FONT);
});

test("a chosen font goes on unstyled text and on nothing else", () => {
  const font = { family: ARIAL, size: 12, colour: null };
  const out = withDefaultFont(
    [
      p(t("plain"), t("bold", [{ type: "bold" }]), t("own", [{ type: "textStyle", attrs: { fontFamily: "Georgia, serif", fontSize: null, color: "#ff0000" } }])),
      { type: "heading", attrs: { level: 1 }, content: [t("Title")] },
      { type: "bulletList", content: [{ type: "listItem", content: [p(t("item"))] }] },
      p(),
    ],
    font,
  );
  const style = (n) => n.marks.find((m) => m.type === "textStyle").attrs;
  assert.equal(style(out[0].content[0]).fontFamily, ARIAL);
  assert.equal(style(out[0].content[0]).fontSize, "12pt");
  assert.deepEqual(out[0].content[1].marks.map((m) => m.type), ["bold", "textStyle"]);
  // The author's own font and colour stay; the missing size is filled in.
  assert.equal(style(out[0].content[2]).fontFamily, "Georgia, serif");
  assert.equal(style(out[0].content[2]).color, "#ff0000");
  assert.equal(style(out[0].content[2]).fontSize, "12pt");
  assert.equal(out[1].content[0].marks, undefined);
  assert.equal(style(out[2].content[0].content[0].content[0]).fontFamily, ARIAL);
  assert.equal(out[3].content.length, 0);
});

test("the original of a reply, from its rule down, keeps its formatting", () => {
  const font = { family: null, size: 14, colour: "#0070c0" };
  const out = withDefaultFont([p(t("My answer")), { type: "horizontalRule" }, p(t("From: Lan")), p(t("Their text"))], font);
  assert.equal(out[0].content[0].marks[0].attrs.fontSize, "14pt");
  assert.equal(out[0].content[0].marks[0].attrs.fontFamily, null);
  assert.equal(out[0].content[0].marks[0].attrs.color, "#0070c0");
  assert.equal(out[2].content[0].marks, undefined);
  assert.equal(out[3].content[0].marks, undefined);
});

test("a size or colour alone does not name a font", () => {
  assert.equal(editorVars({ family: null, size: 14, colour: null }), "--compose-size: 14pt");
  assert.equal(editorVars({ family: null, size: 11, colour: "#c00000" }), "--compose-colour: #c00000");
  assert.equal(editorVars({ family: ARIAL, size: 11, colour: null }), `--compose-font: ${ARIAL}; --compose-size: 11pt`);
});

test("replies use their own font only when asked to", () => {
  const prefs = { composeFont: { family: ARIAL, size: 11, colour: null }, replyOwn: false, replyFont: { family: null, size: 9, colour: null } };
  assert.equal(fontFor(prefs, true).family, ARIAL);
  assert.equal(fontFor({ ...prefs, replyOwn: true }, true).size, 9);
  assert.equal(fontFor({ ...prefs, replyOwn: true }, false).family, ARIAL);
});

test("the system font list uses only characters the core keeps", () => {
  assert.match(SYSTEM_FONT_STACK, /^[A-Za-z0-9 ,'"-]+$/);
  assert.ok(SYSTEM_FONT_STACK.length <= 200);
});

test("the font preferences are stored and read back", () => {
  const data = new Map();
  const storage = () => ({ getItem: (k) => data.get(k) ?? null, setItem: (k, v) => data.set(k, v) });
  assert.deepEqual(loadPrefs(storage).composeFont, DEFAULTS.composeFont);
  savePref(storage, "composeFont", { family: ARIAL, size: 12, colour: "#c00000" });
  savePref(storage, "replyOwn", true);
  savePref(storage, "replyFont", { family: null, size: 9, colour: null });
  const prefs = loadPrefs(storage);
  assert.deepEqual(prefs.composeFont, { family: ARIAL, size: 12, colour: "#c00000" });
  assert.equal(prefs.replyOwn, true);
  assert.equal(prefs.replyFont.size, 9);
});

test("a comment is marked with the name in brackets only when asked to", () => {
  const prefs = { mark: true, name: "", colour: "#0070c0" };
  assert.equal(commentLabel({ ...prefs, mark: false }, "Minh Tran"), "");
  assert.equal(commentLabel(prefs, "Minh Tran"), "[Minh Tran] ");
  assert.equal(commentLabel({ ...prefs, name: "MT" }, "Minh Tran"), "[MT] ");
  assert.equal(commentLabel({ ...prefs, name: " [A]\nB " }, null), "[A B] ");
  assert.equal(commentLabel(prefs, null), "");
  assert.deepEqual(commentStart(prefs, "Minh Tran", "O"), { text: "[Minh Tran] O", colour: "#0070c0" });
});

test("the colour of comments is blue until chosen, and Automatic stays Automatic", () => {
  assert.equal(parseCommentColour(null), "#0070c0");
  assert.equal(parseCommentColour("null"), null);
  assert.equal(parseCommentColour("#c00000"), "#c00000");
  assert.equal(parseCommentColour("#123456"), "#0070c0");
  const data = new Map();
  const storage = () => ({ getItem: (k) => data.get(k) ?? null, setItem: (k, v) => data.set(k, v) });
  savePref(storage, "commentColour", null);
  assert.equal(loadPrefs(storage).commentColour, null);
});
