// Unit tests for card p4-18 (pictures in the body, composer formatting); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { bodyPictureCount, bodyPictureToggle, listedAttachments } from "../src/lib/attachmentList.ts";
import {
  FONT_FAMILIES,
  HIGHLIGHT_COLOURS,
  MAX_BODY_PICTURE_BYTES,
  MAX_BODY_PICTURES_TOTAL,
  bodyPictureProblem,
  clampIndent,
  fontLabel,
} from "../packages/editor/src/composerFormat.ts";

const file = (index, shownInBody) => ({ index, name: `f${index}`, contentType: "image/png", size: 1, inline: shownInBody, shownInBody });

test("pictures shown in the body leave the attachment list unless asked for", () => {
  const all = [file(0, true), file(1, false), file(2, true)];
  assert.deepEqual(listedAttachments(all, false).map((a) => a.index), [1]);
  assert.deepEqual(listedAttachments(all, true).map((a) => a.index), [0, 1, 2]);
  assert.equal(bodyPictureCount(all), 2);
});

test("the toggle names how many pictures the body shows", () => {
  assert.equal(bodyPictureToggle(0, false), null);
  assert.equal(bodyPictureToggle(1, false), "1 picture in the message");
  assert.equal(bodyPictureToggle(3, false), "3 pictures in the message");
  assert.equal(bodyPictureToggle(3, true), "Hide pictures in the message");
});

test("indent stays within what the core keeps", () => {
  assert.equal(clampIndent(-1), 0);
  assert.equal(clampIndent(3), 3);
  assert.equal(clampIndent(11), 10);
  assert.equal(clampIndent(Number.NaN), 0);
  assert.equal(clampIndent(2.7), 2);
});

test("fonts are matched on their first name", () => {
  assert.equal(FONT_FAMILIES[0].value, null);
  assert.equal(fontLabel("Georgia, serif"), "Georgia, serif");
  assert.equal(fontLabel('"Times New Roman", serif'), "'Times New Roman', Times, serif");
  assert.equal(fontLabel("Comic Sans MS"), null);
  assert.equal(fontLabel(null), null);
  // Every font value passes the core's allow-list: letters, digits, spaces, hyphens, quotes, commas.
  for (const f of FONT_FAMILIES) if (f.value) assert.match(f.value, /^[A-Za-z0-9 ,'"-]+$/);
});

test("highlight colours are plain hex colours", () => {
  assert.equal(HIGHLIGHT_COLOURS.length, 15);
  for (const c of HIGHLIGHT_COLOURS) assert.match(c.value, /^#[0-9a-f]{6}$/);
});

test("a body takes pictures up to its limits", () => {
  assert.equal(bodyPictureProblem("", "image/png", 4 * 1024 * 1024), null);
  assert.match(bodyPictureProblem("", "image/png", MAX_BODY_PICTURE_BYTES + 1), /at most 5 MB.*20 MB/);
  assert.match(bodyPictureProblem("", "image/svg+xml", 10), /Only PNG, JPEG, GIF and WebP/);
  const payload = "A".repeat(Math.floor(((MAX_BODY_PICTURES_TOTAL - 100) * 4) / 3));
  const html = `<img src="data:image/png;base64,${payload}">`;
  assert.notEqual(bodyPictureProblem(html, "image/jpeg", 1000), null);
  assert.equal(bodyPictureProblem(html, "image/jpeg", 10), null);
});

// Card ux-26: the "Save all…" notices.
import { canSaveAll, saveAllNotice, savingAllText } from "../src/lib/attachmentList.ts";

test("Save all is offered from two listed attachments", () => {
  assert.equal(canSaveAll([file(0, false)]), false);
  assert.equal(canSaveAll([file(0, false), file(1, false)]), true);
});

test("the Save all notices name the folder, the count and each failure", () => {
  assert.equal(savingAllText(5), "Saving 5 attachments…");
  assert.equal(saveAllNotice({ folder: "Reports", saved: 5, failed: [] }, 5), "Saved 5 attachments to Reports.");
  assert.equal(saveAllNotice({ folder: null, saved: 2, failed: [] }, 2), "Downloaded 2 attachments.");
  assert.equal(
    saveAllNotice({ folder: "Reports", saved: 1, failed: [{ name: "b.pdf", reason: "Cannot save the file: disk full." }] }, 2),
    "Saved 1 of 2 attachments to Reports. Not saved: b.pdf (Cannot save the file: disk full).",
  );
  assert.match(saveAllNotice({ folder: "Reports", saved: 0, failed: [{ name: "a", reason: "x" }, { name: "b", reason: "y" }] }, 2), /^Could not save 2 attachments to Reports\. Not saved: a \(x\); b \(y\)\.$/);
});
