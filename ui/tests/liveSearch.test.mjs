// Unit tests for the running of a search as the user types; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { latestOnly } from "../src/lib/liveSearch.ts";

/** A runner whose calls finish only when the test says so. */
function slow() {
  const started = [];
  const finish = [];
  const run = (value) => {
    started.push(value);
    return new Promise((done) => finish.push(done));
  };
  return { started, finish, run };
}

const tick = () => new Promise((r) => setImmediate(r));

test("an idle runner starts at once", () => {
  const s = slow();
  latestOnly(s.run).request("h");
  assert.deepEqual(s.started, ["h"]);
});

test("requests made while one runs do not queue: only the last one follows", async () => {
  const s = slow();
  const q = latestOnly(s.run);
  for (const text of ["h", "ho", "hop", "hop d"]) q.request(text);
  assert.deepEqual(s.started, ["h"]);
  s.finish[0]();
  await tick();
  assert.deepEqual(s.started, ["h", "hop d"]);
});

test("idle() resolves once the last request has run", async () => {
  const s = slow();
  const q = latestOnly(s.run);
  q.request("a");
  q.request("ab");
  let done = false;
  void q.idle().then(() => (done = true));
  s.finish[0]();
  await tick();
  assert.equal(done, false);
  s.finish[1]();
  await tick();
  assert.equal(done, true);
  await q.idle();
});

test("drop() forgets the waiting request; a later one still runs", async () => {
  const s = slow();
  const q = latestOnly(s.run);
  q.request("a");
  q.request("ab");
  q.drop();
  s.finish[0]();
  await tick();
  assert.deepEqual(s.started, ["a"]);
  q.request("c");
  assert.deepEqual(s.started, ["a", "c"]);
});

test("a failed run does not stop the next one", async () => {
  const started = [];
  const q = latestOnly(async (v) => {
    started.push(v);
    throw new Error("no");
  });
  q.request("a");
  await q.idle();
  q.request("b");
  await q.idle();
  assert.deepEqual(started, ["a", "b"]);
});
