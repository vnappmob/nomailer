// Unit tests for the pointer-based reorder of accounts (card ux-51):
// `reorderAt` (where a dragged account would land) and `trackRowDrag` with a
// custom hit test, on a minimal fake document. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { DRAG_THRESHOLD, reorderAt, startsRowDrag, trackRowDrag } from "../src/lib/rowDrag.ts";

/** Rows 1, 2 and 4, each 40 px high from y = 0, then an end slot 6 px high. */
function listDoc() {
  const rows = [
    { id: "1", top: 0 },
    { id: "2", top: 40 },
    { id: "4", top: 80 },
  ];
  const el = (id, top, height, end = false) => ({
    dataset: { reorder: id },
    hasAttribute: (n) => end && n === "data-reorder-end",
    getBoundingClientRect: () => ({ top, height }),
  });
  const all = [...rows.map((r) => el(r.id, r.top, 40)), el("-1", 120, 6, true)];
  const hit = (y) => all.find((e) => y >= e.getBoundingClientRect().top && y < e.getBoundingClientRect().top + e.getBoundingClientRect().height);
  return {
    elementFromPoint: (_x, y) => {
      const e = hit(y);
      return e ? { closest: (sel) => (sel.includes('data-reorder-group="g"') ? e : null) } : null;
    },
  };
}

test("reorderAt: the upper half of a row means before it, the lower half before the next", () => {
  const doc = listDoc();
  const ids = [1, 2, 4];
  assert.deepEqual(reorderAt(doc, "g", ids, 5, 45), { before: 2 });
  assert.deepEqual(reorderAt(doc, "g", ids, 5, 70), { before: 4 });
  assert.deepEqual(reorderAt(doc, "g", ids, 5, 110), { before: null });
  assert.deepEqual(reorderAt(doc, "g", ids, 5, 122), { before: null });
});

test("reorderAt: nothing under the point, another group, or an unknown id give null", () => {
  const doc = listDoc();
  assert.equal(reorderAt(doc, "g", [1, 2, 4], 5, 500), null);
  assert.equal(reorderAt(doc, "other", [1, 2, 4], 5, 45), null);
  assert.equal(reorderAt(doc, "g", [7, 8, 9], 5, 45), null);
});

test("startsRowDrag: the main button only, without Alt or Ctrl", () => {
  assert.equal(startsRowDrag({ button: 0, altKey: false, ctrlKey: false }), true);
  assert.equal(startsRowDrag({ button: 2, altKey: false, ctrlKey: false }), false);
  assert.equal(startsRowDrag({ button: 0, altKey: true, ctrlKey: false }), false);
  assert.equal(startsRowDrag({ button: 0, altKey: false, ctrlKey: true }), false);
});

/** A fake document holding listeners, a body and a list. */
function trackDoc() {
  const listeners = {};
  const ghosts = [];
  const doc = {
    ...listDoc(),
    addEventListener: (t, f) => ((listeners[t] ??= []).push(f)),
    removeEventListener: (t, f) => (listeners[t] = (listeners[t] ?? []).filter((g) => g !== f)),
    createElement: () => {
      const g = { style: {}, setAttribute() {}, remove: () => ghosts.splice(ghosts.indexOf(g), 1), textContent: "" };
      return g;
    },
    body: { append: (g) => ghosts.push(g) },
  };
  const fire = (t, e) => (listeners[t] ?? []).slice().forEach((f) => f({ preventDefault() {}, stopPropagation() {}, ...e }));
  return { doc, fire, ghosts, listeners };
}

test("trackRowDrag with a custom hit test: threshold, over, drop and end", () => {
  const { doc, fire, ghosts } = trackDoc();
  const log = [];
  trackRowDrag(
    { clientX: 5, clientY: 85 },
    {
      label: () => "Four",
      at: (d, x, y) => reorderAt(d, "g", [1, 2, 4], x, y),
      begin: () => log.push("begin"),
      over: (t) => log.push(["over", t]),
      drop: (t) => log.push(["drop", t]),
      end: () => log.push("end"),
    },
    doc,
  );
  // Under the threshold nothing begins.
  fire("pointermove", { clientX: 5 + DRAG_THRESHOLD - 2, clientY: 85 });
  assert.deepEqual(log, []);
  assert.equal(ghosts.length, 0);
  // Past it the drag begins, with a ghost, and reports the target under the pointer.
  fire("pointermove", { clientX: 8, clientY: 10 });
  assert.equal(ghosts.length, 1);
  assert.equal(ghosts[0].textContent, "Four");
  fire("pointerup", { clientX: 8, clientY: 12 });
  assert.deepEqual(log, ["begin", ["over", { before: 1 }], ["drop", { before: 1 }], "end"]);
  assert.equal(ghosts.length, 0);
});

test("trackRowDrag: Escape cancels without a drop, a press that never moves does nothing", () => {
  const { doc, fire, ghosts } = trackDoc();
  const log = [];
  const hooks = {
    label: () => "x",
    at: (d, x, y) => reorderAt(d, "g", [1, 2, 4], x, y),
    begin: () => log.push("begin"),
    over: () => {},
    drop: () => log.push("drop"),
    end: () => log.push("end"),
  };
  trackRowDrag({ clientX: 5, clientY: 5 }, hooks, doc);
  fire("pointermove", { clientX: 5, clientY: 60 });
  fire("keydown", { key: "Escape" });
  assert.deepEqual(log, ["begin", "end"]);
  assert.equal(ghosts.length, 0);
  log.length = 0;
  trackRowDrag({ clientX: 5, clientY: 5 }, hooks, doc);
  fire("pointerup", { clientX: 5, clientY: 5 });
  assert.deepEqual(log, []);
});
