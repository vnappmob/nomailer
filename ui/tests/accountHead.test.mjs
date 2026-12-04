// Unit tests for the title of an account header (card ux-79). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { accountHeadLabel, accountHeadTitle } from "../src/lib/accountHead.ts";

test("a name that differs from the address is the title and the address the tip", () => {
  assert.deepEqual(accountHeadTitle("Work", "minh.tran@example.test"), { title: "Work", tip: "minh.tran@example.test" });
});

test("a name that is the address gives the address as the title and no tip", () => {
  assert.deepEqual(accountHeadTitle("minh@home.example.test", "minh@home.example.test"), {
    title: "minh@home.example.test",
    tip: null,
  });
});

test("the comparison ignores case and surrounding spaces", () => {
  assert.equal(accountHeadTitle(" Minh@Home.Example.Test ", "minh@home.example.test").tip, null);
});

test("an empty name falls back to the address", () => {
  assert.deepEqual(accountHeadTitle("  ", "a@example.test"), { title: "a@example.test", tip: null });
});

test("the accessible name has the address once", () => {
  assert.equal(accountHeadLabel("Work", "w@example.test"), "Work, w@example.test");
  assert.equal(accountHeadLabel("w@example.test", "w@example.test"), "w@example.test");
});
