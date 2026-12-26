// Unit tests for the appearance preferences; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULTS, KEYS, applyPrefs, loadPrefs, resolveTheme, savePref } from "../src/lib/prefs.ts";

function memory(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    getItem: (k) => (data.has(k) ? data.get(k) : null),
    setItem: (k, v) => data.set(k, String(v)),
    data,
  };
}

test("an empty store gives the defaults: system theme, compact, ribbon, sender images on", () => {
  assert.deepEqual(loadPrefs(() => memory()), DEFAULTS);
  assert.equal(DEFAULTS.senderImages, true);
  // Also for an installation from before the setting (card ux-140).
  assert.equal(loadPrefs(() => memory({ theme: "dark" })).textLinks, true);
});

test("stored values are read back, unknown values fall back", () => {
  const s = memory();
  savePref(() => s, "theme", "dark");
  savePref(() => s, "density", "comfortable");
  savePref(() => s, "commandBar", "simplified");
  savePref(() => s, "senderImages", false);
  savePref(() => s, "textLinks", false);
  savePref(() => s, "conversations", false);
  assert.deepEqual(loadPrefs(() => s), {
    theme: "dark",
    density: "comfortable",
    commandBar: "simplified",
    senderImages: false,
    textLinks: false,
    conversations: false,
    readingPane: "right",
    whenFolderOpens: "newest",
    markReadAfter: 0,
    undoSend: 0,
    readReceipts: "ask",
    receiptsOutside: false,
    followUpReminders: true,
    textZoom: 100,
    spellLanguage: "",
    composeFont: { family: null, size: 11, colour: null },
    replyOwn: false,
    replyFont: { family: null, size: 11, colour: null },
    commentMark: false,
    commentName: "",
    commentColour: "#0070c0",
    officeFiles: "nomailer",
  });
  s.setItem(KEYS.theme, "purple");
  assert.equal(loadPrefs(() => s).theme, "system");
});

test("the older keys keep their meaning", () => {
  const s = memory({ density: "comfortable", groupByConversation: "false" });
  const p = loadPrefs(() => s);
  assert.equal(p.density, "comfortable");
  assert.equal(p.conversations, false);
});

test("a storage that throws gives the defaults and saving does not throw", () => {
  const broken = () => {
    throw new Error("blocked");
  };
  assert.deepEqual(loadPrefs(broken), DEFAULTS);
  assert.doesNotThrow(() => savePref(broken, "theme", "light"));
});

test("the system theme is followed only when the choice is system", () => {
  assert.equal(resolveTheme("system", true), "dark");
  assert.equal(resolveTheme("system", false), "light");
  assert.equal(resolveTheme("light", true), "light");
  assert.equal(resolveTheme("dark", false), "dark");
});

test("the root element gets the theme, density and command bar form", () => {
  const props = new Map();
  const root = { dataset: {}, style: { setProperty: (k, v) => props.set(k, v) } };
  applyPrefs(root, { ...DEFAULTS, density: "comfortable", commandBar: "simplified", textZoom: 120 }, true);
  assert.deepEqual(root.dataset, { theme: "dark", density: "comfortable", commandBar: "simplified", readingPane: "right" });
  assert.equal(props.get("--text-zoom"), "1.2");
});

test("the undo-send delay is one of the offered choices, else off", () => {
  const s = memory();
  assert.equal(loadPrefs(() => s).undoSend, 0);
  savePref(() => s, "undoSend", 10);
  assert.equal(loadPrefs(() => s).undoSend, 10);
  s.setItem(KEYS.undoSend, "7");
  assert.equal(loadPrefs(() => s).undoSend, 0);
  s.setItem(KEYS.undoSend, "forever");
  assert.equal(loadPrefs(() => s).undoSend, 0);
});

test("read receipts default to Always ask and follow-up reminders to on (cards p4-14, p4-23)", () => {
  const s = memory();
  const p = loadPrefs(() => s);
  assert.equal(p.readReceipts, "ask");
  assert.equal(p.receiptsOutside, false);
  assert.equal(p.followUpReminders, true);
  savePref(() => s, "readReceipts", "always");
  savePref(() => s, "receiptsOutside", true);
  savePref(() => s, "followUpReminders", false);
  const q = loadPrefs(() => s);
  assert.equal(q.readReceipts, "always");
  assert.equal(q.receiptsOutside, true);
  assert.equal(q.followUpReminders, false);
  s.setItem(KEYS.readReceipts, "sometimes");
  assert.equal(loadPrefs(() => s).readReceipts, "ask");
});

test("text zoom and the spell-check language are stored and checked (card p4-22)", () => {
  const s = memory();
  assert.equal(loadPrefs(() => s).textZoom, 100);
  savePref(() => s, "textZoom", 130);
  savePref(() => s, "spellLanguage", "vi");
  assert.equal(loadPrefs(() => s).textZoom, 130);
  assert.equal(loadPrefs(() => s).spellLanguage, "vi");
  s.setItem(KEYS.textZoom, "135");
  s.setItem(KEYS.spellLanguage, "xx-YY");
  assert.equal(loadPrefs(() => s).textZoom, 100);
  assert.equal(loadPrefs(() => s).spellLanguage, "");
});

test("the choice for a folder that opens is stored and an unknown value is the default (card ux-29)", () => {
  assert.equal(loadPrefs(() => memory({ [KEYS.whenFolderOpens]: "last" })).whenFolderOpens, "last");
  assert.equal(loadPrefs(() => memory({ [KEYS.whenFolderOpens]: "x" })).whenFolderOpens, "newest");
  assert.equal(DEFAULTS.whenFolderOpens, "newest");
});
