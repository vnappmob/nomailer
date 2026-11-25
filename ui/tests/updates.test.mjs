// Unit tests for the update texts in Settings; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { channelNote, progressText } from "../src/settings/updates.ts";

test("progress reads well before and during the download", () => {
  assert.equal(progressText(null), "Downloading…");
  assert.equal(progressText({ downloaded: 0, total: 100 }), "Downloading…");
  assert.equal(progressText({ downloaded: 2048, total: null }), "Downloading… 2.0 KB");
  assert.equal(
    progressText({ downloaded: 3 * 1024 * 1024, total: 12 * 1024 * 1024 }),
    "Downloading… 3.0 MB of 12 MB (25%)",
  );
});

test("progress never passes 100 percent", () => {
  assert.match(progressText({ downloaded: 2000, total: 1000 }), /\(100%\)$/);
});

test("each channel has its own note", () => {
  assert.notEqual(channelNote("beta"), channelNote("stable"));
});
