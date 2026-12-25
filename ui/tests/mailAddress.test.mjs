// Unit tests for email addresses clicked in a message (card ux-141). Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { addressClicks, showMessage, shownMessage } from "../src/lib/mailAddress.ts";

test("the message shown is the one written from; an opened file and no message are told apart", () => {
  assert.equal(shownMessage(), null);
  const first = showMessage(7);
  assert.equal(shownMessage(), 7);
  const file = showMessage(0);
  // The pane below the viewer may register again (a refresh of its row).
  first();
  const second = showMessage(8);
  assert.equal(shownMessage(), "file");
  file();
  assert.equal(shownMessage(), 8);
  second();
  showMessage(null)();
  // The pane moved on before the click's event arrived: still that message.
  assert.equal(shownMessage(), 8);
  showMessage(0)();
  assert.equal(shownMessage(), "file");
});

test("a double click opens one message, and a later click another", async () => {
  let now = 0;
  const written = [];
  let finish;
  const click = addressClicks(
    (address) => {
      written.push(address);
      return new Promise((resolve) => (finish = resolve));
    },
    () => now,
  );
  click("mailto:a@example.test");
  now = 200;
  click("mailto:a@example.test");
  now = 5000;
  // Still opening.
  click("mailto:a@example.test");
  assert.deepEqual(written, ["mailto:a@example.test"]);
  click("mailto:b@example.test");
  finish();
  await new Promise((resolve) => setTimeout(resolve));
  now = 7000;
  click("mailto:b@example.test");
  assert.deepEqual(written, ["mailto:a@example.test", "mailto:b@example.test", "mailto:b@example.test"]);
});
