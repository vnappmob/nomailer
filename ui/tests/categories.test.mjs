// Unit tests for categories (card p4-23); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  categoryStorage,
  categoryStyle,
  colourToken,
  nameProblem,
  parseList,
  renameProblem,
  shown,
  shownAll,
} from "../src/lib/categories.ts";

/** FNV-1a of the lower-case UTF-8 name, written out independently of the module. */
function reference(name) {
  let h = 0x811c9dc5n;
  for (const b of Buffer.from(name.trim().toLowerCase(), "utf8")) {
    h ^= BigInt(b);
    h = (h * 0x01000193n) & 0xffffffffn;
  }
  return Number(h % 8n) + 1;
}

test("the derived colour is FNV-1a of the name, without regard to case, in the palette", () => {
  for (const name of ["Red", "blue", "Project X", "Khách hàng", "数据", "a"]) {
    assert.equal(colourToken(name), reference(name), name);
    const t = colourToken(name);
    assert.ok(t >= 1 && t <= 8);
  }
  assert.equal(colourToken("Khách hàng"), colourToken(" KHÁCH HÀNG "));
});

test("a stored name takes the master list's case and colour, else its own with a derived colour", () => {
  const list = [{ name: "Project X", colour: 3 }];
  assert.deepEqual(shown("project x", list), { name: "Project X", colour: 3 });
  assert.deepEqual(shown("other", list), { name: "other", colour: colourToken("other") });
  assert.deepEqual(
    shownAll(["zeta", "project x", "alpha"], list).map((c) => c.name),
    ["Project X", "alpha", "zeta"],
  );
  assert.deepEqual(shownAll(undefined, list), []);
});

test("dots and chips read the calendar colour tokens", () => {
  assert.equal(categoryStyle(4), "--c: var(--cal-4); --c-soft: var(--cal-4-soft); --c-text: var(--cal-4-text);");
  assert.match(categoryStyle(42), /--cal-1\)/);
});

test("names are checked: empty, too long, taken without regard to case", () => {
  const list = [{ name: "Red", colour: 1 }];
  assert.equal(nameProblem("Blue", list), null);
  assert.match(nameProblem("  ", list), /Enter a name/);
  assert.match(nameProblem("x".repeat(65), list), /at most 64/);
  assert.match(nameProblem("RED", list), /already/);
  assert.equal(nameProblem("RED", list, "Red"), null);
  assert.equal(renameProblem("Red", "RED"), null);
  assert.match(renameProblem("Red", "Crimson"), /capitalization/);
});

test("the web client keeps the list per account and drops malformed entries", () => {
  const data = new Map();
  const store = categoryStorage(() => ({ getItem: (k) => data.get(k) ?? null, setItem: (k, v) => data.set(k, v) }));
  assert.deepEqual(store.get(1), []);
  store.set(1, [{ name: " Red ", colour: 2 }]);
  assert.deepEqual(store.get(1), [{ name: "Red", colour: 2 }]);
  assert.deepEqual(store.get(2), []);
  assert.throws(() => store.set(1, [{ name: "a", colour: 1 }, { name: "A", colour: 2 }]), /already/);
  assert.deepEqual(parseList('[{"name":"x","colour":12},{"name":3},null]'), [{ name: "x", colour: 8 }]);
  assert.deepEqual(parseList("not json"), []);
});
