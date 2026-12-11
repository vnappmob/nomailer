// Unit tests for Report a problem (card ux-127, D104).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  canSend,
  defaultFrom,
  fromLabel,
  fromNote,
  isSupportAddress,
  notSentChoice,
  problemChoices,
  sameChoice,
  senders,
  sentText,
  serverErrorChoice,
  signInChoice,
} from "../src/lib/reportProblem.ts";

const work = { id: 1, name: "Work", username: "minh.tran@example.test" };
const personal = { id: 2, name: "Personal", username: "minh@home.example.test" };
const linked = { id: 3, name: "Team", username: "team@example.test", parentId: 1 };
const subscription = { id: 4, name: "Holidays", username: "", mail: false };

test("the support contact must be one address", () => {
  for (const good of ["support@example.test", " a.b+c@mail.example.test "]) assert.ok(isSupportAddress(good), good);
  for (const bad of ["", "support", "support@", "@example.test", "support@example", "a@b@example.test", "a b@example.test", "Support <s@example.test>", "s@example.test, t@example.test", "s@.test", "s@example.", "s@example..test"]) {
    assert.ok(!isSupportAddress(bad), bad);
  }
});

test("From lists the user's own mail accounts", () => {
  assert.deepEqual(senders([work, personal, linked, subscription]).map((a) => a.id), [1, 2]);
  assert.equal(fromLabel(work), "Work (minh.tran@example.test)");
  assert.equal(fromLabel({ id: 9, name: "x@example.test", username: "x@example.test" }), "x@example.test");
});

test("From avoids an account that cannot send", () => {
  assert.equal(defaultFrom([work, personal], [], 2), 2);
  assert.equal(defaultFrom([work, personal], [2], 2), 1);
  assert.equal(defaultFrom([work, { ...personal, sendingOff: true }], [1], 2), 2);
  assert.equal(defaultFrom([work, personal], [], null), 1);
  assert.equal(defaultFrom([], [], null), null);
  assert.ok(!canSend({ ...work, sendingOff: true }, []));
  assert.ok(!canSend(work, [1]));
});

test("About offers the problems the app shows, with the opened one", () => {
  const choices = problemChoices([work, personal], [2], [1]);
  assert.deepEqual(
    choices.map((c) => c.label),
    ["Personal can’t sign in", "A message from Work wasn’t sent"],
  );
  assert.deepEqual(choices[0], { label: "Personal can’t sign in", kind: "signIn", accountId: 2 });
  // Opened from Calendar's error notice: added once.
  const server = serverErrorChoice(personal);
  assert.equal(problemChoices([work, personal], [], [], server).length, 1);
  assert.equal(problemChoices([work, personal], [2], [], signInChoice(personal)).length, 1);
  assert.ok(sameChoice(notSentChoice(work), notSentChoice(work)));
  assert.ok(!sameChoice(notSentChoice(work), null));
  assert.ok(sameChoice(null, null));
});

test("the line under From says why", () => {
  assert.equal(
    fromNote(work, signInChoice(personal), [work, personal], [2]),
    "Personal can’t send until you sign in again, so the report goes from Work.",
  );
  assert.equal(
    fromNote(personal, signInChoice(personal), [work, personal], [2]),
    "Personal can’t send right now; the report waits in the Outbox until it can.",
  );
  assert.equal(fromNote(work, null, [work, personal], []), null);
});

test("the toast after Send", () => {
  assert.equal(sentText(false), "Report sent to Support. A copy is in Sent Items.");
  assert.match(sentText(true), /^You’re offline\. Your report is in the Outbox/);
});
