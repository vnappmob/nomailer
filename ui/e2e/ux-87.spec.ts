/**
 * Card ux-87: calendar and contacts changes the server refused ("Refused
 * calendar and contacts changes (card ux-87)" in docs/02-architecture.md and
 * docs/06-design-system.md; approved screens `cal-changes-refused`,
 * `contacts-changes-refused`, `mail-changes-refused-menu` and
 * `mail-invitation-answer-refused`). The stub bridge answers with synthetic
 * refusals on `example.test`; a Dismiss removes the record in the page.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

type Which = "calendar" | "contacts" | "both" | "answer" | "popover";

async function setup(page: Page, which: Which) {
  await pinClock(page);
  await page.addInitScript((which) => {
    window.__nomailerStubProps = { "calendar.scheduling": true };
    const base = { accountId: 1, collectionId: 1, uid: null, start: null, organizer: null, open: false };
    const calendar = [
      { ...base, id: 3, at: 300, item: "event", action: "save", objectId: 21, uid: "team@example.test", title: "Team meeting", start: "2026-11-27T10:00:00", reason: "permission", open: true },
      { ...base, id: 2, at: 200, item: "event", action: "create", objectId: null, title: "Budget sync", start: "2026-11-30T09:00:00", reason: "other" },
      { ...base, id: 1, at: 100, item: "calendar", action: "colour", objectId: null, title: "Calendar", reason: "permission" },
    ];
    const contacts = [{ ...base, id: 4, at: 400, item: "contact", action: "save", objectId: 33, title: "Casey Sample", reason: "changed", open: true }];
    const answer = [
      { ...base, id: 5, at: 500, item: "event", action: "accept", objectId: 41, uid: "review@example.test", title: "Design review", start: "2026-11-27T15:00:00", organizer: "Organizer Example", reason: "other", open: true },
    ];
    const popover = [{ ...answer[0], id: 6, objectId: 21, uid: "team@example.test", title: "Team meeting", action: "decline", reason: "permission" }];
    let list: Record<string, unknown>[] =
      which === "calendar" ? calendar : which === "contacts" ? contacts : which === "both" ? [...calendar, ...contacts] : which === "popover" ? popover : answer;
    window.__nomailerStubOverrides = {
      listRefusedPimChanges: () => list,
      dismissRefusedPimChange: (_account: unknown, id: unknown) => {
        list = list.filter((r) => r.id !== id);
      },
      "calendar.loadInvitation": () => ({
        method: "REQUEST",
        title: "Design review",
        start: new Date(2026, 10, 27, 15, 0).getTime(),
        end: new Date(2026, 10, 27, 16, 0).getTime(),
        allDay: false,
        recurring: false,
        location: null,
        organizer: "Organizer Example",
        attendees: 3,
        canRespond: true,
        eventId: 41,
        uid: "review@example.test",
        myStatus: null,
        freshness: "same",
        changes: [],
        previous: null,
        recurrenceId: null,
        sequence: 0,
      }),
      "calendar.respondInvitation": () => ({ replyQueued: true }),
      // The stub's "Team meeting", today 10:00.
      "calendar.loadEvent": () => {
        const start = new Date();
        start.setHours(10, 0, 0, 0);
        return { eventId: 21, id: 21, title: "Team meeting", start: start.getTime(), end: start.getTime() + 3_600_000, allDay: false, myStatus: null };
      },
    };
  }, which);
  await page.goto("/");
}

test("the calendar notice lists refused changes with Open only where the item is there", async ({ page }) => {
  await setup(page, "calendar");
  // The status bar counts every module's refused changes; all are in Calendar, so it goes there.
  const count = page.getByRole("button", { name: "3 changes not saved" });
  await expect(count).toBeVisible();
  await count.click();
  const notice = page.getByRole("region", { name: "Changes not saved" });
  await expect(notice).toBeFocused();
  await expect(notice).toContainText("3 changes could not be saved.");
  await expect(notice).toContainText("Each one is undone, so the calendar shows what the server has.");
  const lines = notice.locator("li");
  await expect(lines).toHaveCount(3);
  await expect(lines.nth(0)).toContainText("Save event · Team meeting, Fri 27 Nov");
  await expect(lines.nth(0)).toContainText("You don't have permission to change this calendar. Open the event to see what is saved.");
  await expect(lines.nth(0).getByRole("button", { name: "Open" })).toBeVisible();
  await expect(lines.nth(1)).toContainText("Create event · Budget sync, Mon 30 Nov");
  await expect(lines.nth(1)).toContainText("The server refused the change. Create it again to keep it.");
  await expect(lines.nth(1).getByRole("button", { name: "Open" })).toHaveCount(0);
  await expect(lines.nth(2)).toContainText("Change calendar colour · Calendar");
  await expect(lines.nth(2).getByRole("button", { name: "Open" })).toHaveCount(0);
  // The column's "Couldn't save" row has the same count.
  await expect(page.getByRole("button", { name: /Couldn't save\s*3/ })).toBeVisible();

  await lines.nth(1).getByRole("button", { name: "Dismiss" }).click();
  await expect(lines).toHaveCount(2);
  expect(await argsOf(page, "dismissRefusedPimChange")).toEqual([[1, 2]]);
  await expect(page.getByRole("button", { name: "2 changes not saved" })).toBeVisible();

  await notice.getByRole("button", { name: "Dismiss all" }).click();
  await expect(notice).toHaveCount(0);
  await expect(page.getByRole("button", { name: /changes? not saved/ })).toHaveCount(0);
});

test("Open shows the event", async ({ page }) => {
  await setup(page, "calendar");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const notice = page.getByRole("region", { name: "Changes not saved" });
  await notice.locator("li").first().getByRole("button", { name: "Open" }).click();
  await expect(page.getByRole("dialog", { name: "Team meeting" })).toBeVisible();
});

test("the contacts notice sits in the narrow list with its buttons under the reason", async ({ page }) => {
  await setup(page, "contacts");
  await page.getByRole("button", { name: "1 change not saved" }).click();
  const notice = page.getByRole("region", { name: "Changes not saved" });
  await expect(notice).toBeFocused();
  await expect(notice).toContainText("1 change could not be saved. It is undone, so the list shows what the server has.");
  await expect(notice).toContainText("Save contact · Casey Sample");
  await expect(notice).toContainText("It was changed on the server at the same time.");
  await expect(notice.getByRole("button", { name: "Dismiss all" })).toHaveCount(0);
  await notice.getByRole("button", { name: "Open" }).click();
  await expect(page.locator("#contact-33")).toHaveAttribute("aria-current", "true");
});

test("changes in several modules open a menu, the open module first", async ({ page }) => {
  await setup(page, "both");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await page.getByRole("button", { name: "4 changes not saved" }).click();
  const menu = page.getByRole("menu", { name: "Changes not saved" });
  await expect(menu).toBeVisible();
  await expect(menu).toContainText("Changes not saved, by where they were made:");
  const items = menu.getByRole("menuitem");
  await expect(items).toHaveCount(2);
  await expect(items.nth(0)).toHaveText(/Contacts\s*1/);
  await expect(items.nth(1)).toHaveText(/Calendar\s*3/);
  await expect(items.nth(0)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);

  await page.getByRole("button", { name: "4 changes not saved" }).click();
  await menu.getByRole("menuitem", { name: /Calendar/ }).click();
  await expect(menu).toHaveCount(0);
  const notice = page.getByRole("region", { name: "Changes not saved" });
  await expect(notice).toBeFocused();
  await expect(notice).toContainText("3 changes could not be saved.");
});

test("the invitation card shows a refused answer until it is dismissed", async ({ page }) => {
  await setup(page, "answer");
  await page.locator("button.row").first().click();
  const line = page.locator("[data-refused-answer]");
  await expect(line).toBeVisible();
  await expect(line).toHaveAttribute("role", "status");
  await expect(line).toContainText(
    "Your answer (Accept) was not saved. The server refused it, so Organizer Example was not told. Choose an answer again.",
  );
  // The answer buttons stay: answering again is how to make it again.
  await expect(page.getByRole("button", { name: "Accept" })).toBeVisible();
  await line.getByRole("button", { name: "Dismiss" }).click();
  await expect(line).toHaveCount(0);
  expect(await argsOf(page, "dismissRefusedPimChange")).toEqual([[1, 5]]);
});

test("the event popover shows the same line for a refused answer", async ({ page }) => {
  await setup(page, "popover");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /^Team meeting 10:00/ }).click();
  const line = page.getByRole("dialog", { name: "Team meeting" }).locator("[data-refused-answer]");
  await expect(line).toContainText(
    "Your answer (Decline) was not saved. You don't have permission to change this calendar, so Organizer Example was not told. Choose an answer again.",
  );
  await line.getByRole("button", { name: "Dismiss" }).click();
  await expect(line).toHaveCount(0);
  expect(await argsOf(page, "dismissRefusedPimChange")).toEqual([[1, 6]]);
});

// Card ux-88: the message window's capability grants no calendar commands, so it shows no
// invitation card (and no refused-answer line); the stub gives it the same invitation the
// main window shows.
test("the message window shows no invitation card", async ({ page }) => {
  await pinClock(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      "calendar.loadInvitation": () => ({
        method: "REQUEST", title: "Design review", start: new Date(2026, 10, 27, 15, 0).getTime(), end: new Date(2026, 10, 27, 16, 0).getTime(),
        allDay: false, recurring: false, location: null, organizer: "Organizer Example", attendees: 3, canRespond: true,
        eventId: 41, uid: "review@example.test", myStatus: null, freshness: "same", changes: [], previous: null, recurrenceId: null, sequence: 0,
      }),
      listRefusedPimChanges: () => [
        { id: 5, at: 500, accountId: 1, collectionId: 1, item: "event", action: "accept", objectId: 41, uid: "review@example.test", title: "Design review", start: null, organizer: "Organizer Example", reason: "other", open: true },
      ],
    };
  });
  await page.goto("/?window=message&email=1");
  await expect(page.locator(".toolbar, .window").first()).toBeVisible();
  await expect(page.locator("[data-refused-answer]")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Accept" })).toHaveCount(0);
  await expect(page.getByText("Design review")).toHaveCount(0);
});
