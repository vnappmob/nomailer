import { test } from "node:test";
import assert from "node:assert/strict";

import { paneOrder, presetLabel, PRESETS, shareMenuLabel, shareTitle, summaryText, isLinked } from "../src/lib/sharing.ts";
import { chooseFrom, fromKey, loadFromGroups, onBehalfNote } from "../src/lib/fromAccounts.ts";

test("presets are named as in Outlook, with Custom for anything else", () => {
  assert.deepEqual(PRESETS.map((p) => p.label), ["Reviewer", "Editor", "Owner"]);
  assert.equal(presetLabel("editor"), "Editor");
  assert.equal(presetLabel(null), "Custom");
});

test("titles and menu items", () => {
  assert.equal(shareTitle("Team"), "Share “Team”");
  assert.equal(shareMenuLabel("folder"), "Share folder…");
  assert.equal(shareMenuLabel("calendar"), "Share calendar…");
  assert.equal(shareMenuLabel("addressBook"), "Share address book…");
});

test("linked accounts follow their parent in the folder pane", () => {
  const accounts = [
    { id: 1, parentId: null },
    { id: 2, parentId: null },
    { id: 3, parentId: 1 },
    { id: 4, parentId: 2 },
    { id: 5, parentId: 9 },
  ];
  assert.deepEqual(paneOrder(accounts).map((a) => a.id), [1, 3, 2, 4, 5]);
  assert.equal(isLinked({ parentId: 3 }), true);
  assert.equal(isLinked({}), false);
});

test("summary of what is shared", () => {
  assert.equal(
    summaryText({ folders: [{}, {}, {}], calendars: [{}], addressBooks: [{}] }),
    "3 folders, 1 calendar, 1 address book",
  );
  assert.equal(summaryText({ folders: [], calendars: [], addressBooks: [] }), "Nothing yet; it appears after the next sync");
});

const source = {
  listAccounts: async () => [
    { id: 1, name: "Me", parentId: null },
    { id: 7, name: "Team Mailbox", parentId: 1, ownerEmail: "team@example.test", sendOnBehalf: true },
    { id: 8, name: "unknown@example.test", parentId: 1, ownerEmail: null, sendOnBehalf: true },
    // Shared without the right to send on the owner's behalf: not offered.
    { id: 9, name: "Dana", parentId: 1, ownerEmail: "dana@example.test", sendOnBehalf: false },
  ],
  listIdentities: async (id) =>
    id === 1
      ? [
          { id: 10, name: "Me", email: "me@example.test" },
          { id: 11, name: "Me (work)", email: "work@example.test" },
        ]
      : [],
};

test("on behalf choices come from linked accounts with an owner address", async () => {
  const groups = await loadFromGroups(source, 1);
  assert.equal(groups.length, 1);
  assert.deepEqual(groups[0].onBehalf, [
    { linkedAccountId: 7, owner: { name: "Team Mailbox", email: "team@example.test" } },
  ]);
  assert.equal(fromKey(11, null, groups), "i:11");
  assert.equal(fromKey(10, { name: null, email: "TEAM@example.test" }, groups), "b:7");
  // Choosing on behalf keeps the identity of the sending account.
  assert.deepEqual(chooseFrom("b:7", groups, 11), {
    identityId: 11,
    onBehalfOf: { name: "Team Mailbox", email: "team@example.test" },
  });
  // From another account's identity it takes the sending account's first.
  assert.equal(chooseFrom("b:7", groups, 99).identityId, 10);
  assert.deepEqual(chooseFrom("i:10", groups, 11), { identityId: 10, onBehalfOf: null });
  assert.equal(
    onBehalfNote({ name: "Me", email: "me@example.test" }, { name: "Team Mailbox", email: "team@example.test" }),
    "Recipients see: Me on behalf of Team Mailbox.",
  );
});
