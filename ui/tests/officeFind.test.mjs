// How many matches and comments the window of an Office file takes (card ux-142).
import assert from "node:assert/strict";
import { test } from "node:test";
import { firstComments } from "../office/comments.ts";
import { limited } from "../office/findLimit.ts";

/** As the packages search: from match to match. */
function every(text, what) {
  const out = [];
  for (let at = text.indexOf(what); at >= 0; at = text.indexOf(what, at + what.length)) out.push(at);
  return out;
}

test("a search ends at its limit and says that there was more", () => {
  const text = "ab ".repeat(100_000);
  assert.deepEqual(limited(3, () => every(text, "a")), { found: [0, 3, 6], more: true });
  // Over several texts together.
  const parts = limited(5, () => ["aaa", "aaa", "aaa"].flatMap((t) => every(t, "a")));
  assert.deepEqual([parts.found.length, parts.more], [5, true]);
  const start = performance.now();
  assert.equal(limited(1000, () => every("a".repeat(3_000_000), "a")).found.length, 1000);
  assert.ok(performance.now() - start < 500);
});

test("a search with no more matches than the limit is as ever", () => {
  assert.deepEqual(limited(3, () => every("a a a", "a")), { found: [0, 2, 4], more: false });
  assert.deepEqual(limited(3, () => every("none", "x")), { found: [], more: false });
});

test("nothing outside the search is limited, also after one that fails", () => {
  const plain = String.prototype.indexOf;
  assert.throws(() => limited(1, () => { throw new Error("no"); }), /no/);
  assert.equal(String.prototype.indexOf, plain);
  assert.equal(every("aaaa", "a").length, 4);
});

const comment = (id, start, parent = null) => ({ id, start, parent });

test("all comments stay when there are not too many", () => {
  const all = [comment("2", [5, 0]), comment("1", [1, 0])];
  assert.equal(firstComments(all, 2), all);
});

test("the first comments of the text stay, each with its replies", () => {
  const all = [comment("9", null), comment("5", [5, 0]), comment("1", [1, 4]), comment("0", [1, 2]), comment("r", [1, 2], "0"), comment("s", [5, 0], "5")];
  const ids = (most) => firstComments(all, most).map((c) => c.id);
  assert.deepEqual(ids(1), ["0"]);
  assert.deepEqual(ids(3), ["0", "r", "1"]);
  assert.deepEqual(ids(5), ["0", "r", "1", "5", "s"]);
});

test("comments that name each other as parents take no time", () => {
  const all = Array.from({ length: 50_000 }, (_, i) => comment(String(i), [0, i], String((i + 1) % 50_000)));
  const start = performance.now();
  assert.ok(firstComments(all, 1000).length <= 1000);
  assert.ok(performance.now() - start < 1000);
});
