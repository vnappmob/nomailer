// Unit tests for refused calendar and contacts changes (card ux-87); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  actionLabel,
  answerFor,
  canOpen,
  countsByModule,
  dayLabel,
  invitationLine,
  itemLabel,
  moduleOf,
  noticeText,
  noticeTitle,
  reasonText,
  unsavedTarget,
} from "../src/lib/refusedPim.ts";

const r = (over) => ({
  id: 1,
  accountId: 1,
  at: 100,
  item: "event",
  action: "save",
  objectId: 5,
  collectionId: null,
  uid: "uid-1",
  title: "Supplier visit",
  start: "2026-11-25T10:00:00",
  organizer: null,
  reason: "other",
  open: true,
  ...over,
});

test("lines read as in the approved mockup", () => {
  assert.equal(actionLabel(r({ action: "accept" })), "Accept invitation");
  assert.equal(actionLabel(r({ action: "tentative" })), "Tentatively accept invitation");
  assert.equal(actionLabel(r({ action: "decline" })), "Decline invitation");
  assert.equal(actionLabel(r({ action: "delete" })), "Delete event");
  assert.equal(actionLabel(r({ item: "contact" })), "Save contact");
  assert.equal(actionLabel(r({ item: "group", action: "create" })), "Create contact group");
  assert.equal(actionLabel(r({ item: "calendar", action: "colour" })), "Change calendar colour");
  assert.equal(actionLabel(r({ item: "addressBook", action: "share" })), "Share address book");
  assert.equal(itemLabel(r()), "Supplier visit, Wed 25 Nov");
  assert.equal(itemLabel(r({ item: "contact", title: "Harbor Supplies Billing", start: null })), "Harbor Supplies Billing");
  assert.equal(itemLabel(r({ title: " " })), "(no title), Wed 25 Nov");
  assert.equal(dayLabel("2026-11-27"), "Fri 27 Nov");
  assert.equal(dayLabel(null), null);
});

test("reasons come from the class, never the server", () => {
  assert.equal(
    reasonText(r({ action: "accept", organizer: "Lan Nguyen" })),
    "The server refused your answer. Lan Nguyen was not told; answer again from the invitation or the event.",
  );
  assert.equal(reasonText(r({ action: "decline", organizer: null, reason: "changed" })).startsWith("The server refused your answer. The organizer was not told"), true);
  assert.equal(
    reasonText(r({ reason: "changed" })),
    "It was changed on the server at the same time. Open it to see the saved version, then make your change again.",
  );
  assert.equal(reasonText(r({ action: "delete", reason: "permission" })), "You don't have permission to change this calendar. The event is back.");
  assert.equal(
    reasonText(r({ item: "contact", reason: "permission" })),
    "You don't have permission to change this address book. Open the contact to see what is saved.",
  );
  assert.equal(reasonText(r({ item: "calendar", action: "colour", reason: "permission" })), "You don't have permission to change this calendar.");
  assert.equal(reasonText(r({ reason: "gone" })), "It was deleted on the server.");
  assert.equal(reasonText(r({ reason: "full" })), "The account is full.");
  assert.equal(reasonText(r({ item: "contact", action: "create" })), "The server refused the change. Create it again to keep it.");
});

test("Open only while the item is on the server, never for a collection", () => {
  assert.equal(canOpen(r()), true);
  assert.equal(canOpen(r({ open: false })), false);
  assert.equal(canOpen(r({ item: "calendar", objectId: null, open: false })), false);
});

test("notices count", () => {
  assert.equal(noticeTitle(1), "1 change could not be saved.");
  assert.equal(noticeTitle(4), "4 changes could not be saved.");
  assert.equal(noticeText(1, "contacts"), "It is undone, so the list shows what the server has.");
  assert.equal(
    noticeText(4, "calendar"),
    "Each one is undone, so the calendar shows what the server has. Open an item to make the change again.",
  );
});

test("the invitation card finds the newest refused answer by uid or event", () => {
  const list = [
    r({ id: 1, action: "accept", at: 1, uid: "u" }),
    r({ id: 2, action: "decline", at: 5, uid: "u" }),
    r({ id: 3, action: "save", at: 9, uid: "u" }),
    r({ id: 4, action: "tentative", at: 7, uid: "other", objectId: 41 }),
  ];
  assert.equal(answerFor(list, { uid: "u" })?.id, 2);
  assert.equal(answerFor(list, { eventId: 41 })?.id, 4);
  assert.equal(answerFor(list, { uid: "none", eventId: null }), null);
  assert.deepEqual(invitationLine(r({ action: "accept", organizer: "Lan Nguyen" })), {
    head: "Your answer (Accept) was not saved.",
    text: "The server refused it, so Lan Nguyen was not told. Choose an answer again.",
  });
  assert.equal(
    invitationLine(r({ action: "tentative", organizer: "Lan Nguyen", reason: "permission" })).text,
    "You don't have permission to change this calendar, so Lan Nguyen was not told. Choose an answer again.",
  );
});

test("the status bar leads to the module, or a menu when several have failures", () => {
  const pim = [r({ item: "event" }), r({ item: "calendar" }), r({ item: "contact" })];
  assert.equal(moduleOf(r({ item: "group" })), "contacts");
  assert.deepEqual(countsByModule(pim, 0), [
    { module: "calendar", count: 2 },
    { module: "contacts", count: 1 },
  ]);
  assert.deepEqual(unsavedTarget(countsByModule([r()], 0), "mail"), { kind: "focus", module: "calendar" });
  assert.deepEqual(unsavedTarget(countsByModule([], 2), "mail"), { kind: "focus", module: "mail" });
  assert.deepEqual(unsavedTarget(countsByModule(pim, 1), "contacts"), {
    kind: "menu",
    modules: [
      { module: "contacts", count: 1 },
      { module: "mail", count: 1 },
      { module: "calendar", count: 2 },
    ],
  });
  assert.deepEqual(unsavedTarget([], "mail"), { kind: "none" });
});
