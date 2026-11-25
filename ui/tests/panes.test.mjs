// Unit tests for the pane width logic. Node runs the TypeScript module directly
// (type stripping); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  PANE_LIMITS,
  READER_MIN,
  STORAGE_KEY,
  defaultWidths,
  fitWidths,
  loadWidths,
  maxWidth,
  parseWidths,
  resize,
  saveWidths,
} from "../src/lib/panes.ts";

test("the defaults follow the design and fit the default window", () => {
  assert.deepEqual(defaultWidths(), { folders: 232, list: 360 });
  assert.deepEqual(fitWidths(defaultWidths(), 1200), { folders: 232, list: 360 });
});

test("a wide window shows the chosen widths unchanged", () => {
  assert.deepEqual(fitWidths({ folders: 300, list: 500 }, 1600), { folders: 300, list: 500 });
});

test("a narrow window shrinks the list first, then the folder pane", () => {
  // 232 + 360 + 400 = 992; 950 is 42 short, all of it from the list.
  assert.deepEqual(fitWidths(defaultWidths(), 950), { folders: 232, list: 318 });
  // 900: the list stops at its minimum and the folder pane gives the rest.
  const fitted = fitWidths(defaultWidths(), 900);
  assert.equal(fitted.list, PANE_LIMITS.list.min);
  assert.equal(fitted.folders, 900 - READER_MIN - PANE_LIMITS.list.min);
});

test("a very narrow window never goes below the minimums", () => {
  assert.deepEqual(fitWidths(defaultWidths(), 500), { folders: PANE_LIMITS.folders.min, list: PANE_LIMITS.list.min });
});

test("resizing keeps a pane within its limits and the room left", () => {
  const pref = defaultWidths();
  assert.equal(resize(pref, "folders", 10, 1400).folders, PANE_LIMITS.folders.min);
  assert.equal(resize(pref, "folders", 9999, 1400).folders, PANE_LIMITS.folders.max);
  // 1000 wide: the list may grow to 1000 - 232 - 400 = 368 only.
  assert.equal(maxWidth("list", fitWidths(pref, 1000), 1000), 368);
  assert.equal(resize(pref, "list", 500, 1000).list, 368);
  assert.equal(resize(pref, "list", 300.6, 1400).list, 301);
});

test("resizing leaves the other pane as shown", () => {
  assert.deepEqual(resize({ folders: 250, list: 400 }, "list", 420, 1400), { folders: 250, list: 420 });
});

test("stored widths are read back, clamped, and fall back when malformed", () => {
  assert.deepEqual(parseWidths(null), defaultWidths());
  assert.deepEqual(parseWidths("not json"), defaultWidths());
  assert.deepEqual(parseWidths("[1,2]"), defaultWidths());
  assert.deepEqual(parseWidths('{"folders":"wide","list":null}'), defaultWidths());
  assert.deepEqual(parseWidths('{"folders":250.4,"list":9999}'), { folders: 250, list: PANE_LIMITS.list.max });
  assert.deepEqual(parseWidths('{"folders":1}'), { folders: PANE_LIMITS.folders.min, list: 360 });
});

test("widths survive a save and load, and storage failures are tolerated", () => {
  const items = new Map();
  const storage = () => ({ getItem: (k) => items.get(k) ?? null, setItem: (k, v) => void items.set(k, v) });
  saveWidths(storage, { folders: 260, list: 420 });
  assert.equal(items.get(STORAGE_KEY), '{"folders":260,"list":420}');
  assert.deepEqual(loadWidths(storage), { folders: 260, list: 420 });

  const blocked = () => {
    throw new Error("storage blocked");
  };
  assert.deepEqual(loadWidths(blocked), defaultWidths());
  assert.doesNotThrow(() => saveWidths(blocked, defaultWidths()));
});
