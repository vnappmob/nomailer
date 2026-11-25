// Unit tests for the floating composer dock state; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  MAX_PANELS,
  TOO_MANY,
  close,
  emptyDock,
  escape,
  expandedLimit,
  frontPanel,
  minimise,
  open,
  resized,
  restore,
  setSubject,
  titleFor,
  toggleMaximise,
} from "../src/lib/composerDock.ts";

const WIDE = 1400;
const MID = 900;
const NARROW = 600;
const d = (id) => ({ draftId: id, accountId: 1, subject: "" });
const modes = (dock) => dock.panels.map((p) => `${p.draftId}:${p.mode}`).join(" ");
const opened = (ids, width) => ids.reduce((dock, id) => open(dock, d(id), width).dock, emptyDock);

test("the title is the subject, or New message", () => {
  assert.equal(titleFor("  "), "New message");
  assert.equal(titleFor(" Plan "), "Plan");
});

test("how many panels may be expanded depends on the width", () => {
  assert.equal(expandedLimit(1100), 2);
  assert.equal(expandedLimit(1099), 1);
});

test("a wide window keeps two panels expanded and minimises the one used longest ago", () => {
  assert.equal(modes(opened([1, 2], WIDE)), "1:expanded 2:expanded");
  assert.equal(modes(opened([1, 2, 3], WIDE)), "1:minimised 2:expanded 3:expanded");
});

test("a medium window keeps one panel expanded", () => {
  assert.equal(modes(opened([1, 2], MID)), "1:minimised 2:expanded");
});

test("restoring a panel minimises the older expanded one, not itself", () => {
  const dock = restore(opened([1, 2, 3], WIDE), 1, WIDE);
  assert.equal(modes(dock), "1:expanded 2:minimised 3:expanded");
});

test("a fifth draft is refused and the dock is unchanged", () => {
  const full = opened([1, 2, 3, 4], WIDE);
  assert.equal(full.panels.length, MAX_PANELS);
  const r = open(full, d(5), WIDE);
  assert.equal(r.refused, TOO_MANY);
  assert.equal(r.dock, full);
});

test("opening a draft that is open brings it forward and does not duplicate it", () => {
  const dock = minimise(opened([1], WIDE), 1);
  const r = open(dock, d(1), WIDE);
  assert.equal(r.refused, null);
  assert.equal(modes(r.dock), "1:expanded");
  assert.equal(r.dock.panels.length, 1);
});

test("closing frees a place", () => {
  const full = opened([1, 2, 3, 4], WIDE);
  const r = open(close(full, 2), d(5), WIDE);
  assert.equal(r.refused, null);
  assert.equal(r.dock.panels.length, 4);
});

test("maximise toggles, only one panel is maximised, and it is not offered on a narrow window", () => {
  let dock = opened([1, 2], WIDE);
  dock = toggleMaximise(dock, 1, WIDE);
  assert.equal(frontPanel(dock)?.draftId, 1);
  dock = toggleMaximise(dock, 2, WIDE);
  assert.equal(dock.panels.filter((p) => p.mode === "maximised").length, 1);
  assert.equal(frontPanel(dock)?.draftId, 2);
  dock = toggleMaximise(dock, 2, WIDE);
  assert.ok(dock.panels.every((p) => p.mode !== "maximised"));
  const narrow = opened([1], NARROW);
  assert.equal(toggleMaximise(narrow, 1, NARROW), narrow);
});

test("Escape returns from maximised, then minimises, and never closes", () => {
  let dock = toggleMaximise(opened([1], WIDE), 1, WIDE);
  dock = escape(dock, 1, WIDE);
  assert.equal(modes(dock), "1:expanded");
  dock = escape(dock, 1, WIDE);
  assert.equal(modes(dock), "1:minimised");
  dock = escape(dock, 1, WIDE);
  assert.equal(modes(dock), "1:minimised");
  assert.equal(dock.panels.length, 1);
});

test("shrinking the window minimises extra panels and returns a maximised one to the dock", () => {
  let dock = opened([1, 2], WIDE);
  dock = resized(dock, MID);
  assert.equal(modes(dock), "1:minimised 2:expanded");
  dock = toggleMaximise(dock, 2, MID);
  dock = resized(dock, NARROW);
  assert.equal(modes(dock), "1:minimised 2:expanded");
});

test("the subject follows typing; an unknown draft changes nothing", () => {
  const dock = opened([1], WIDE);
  assert.equal(setSubject(dock, 1, "Hello").panels[0].subject, "Hello");
  assert.equal(setSubject(dock, 9, "x"), dock);
  assert.equal(setSubject(dock, 1, ""), dock);
});
