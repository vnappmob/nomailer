/**
 * Card ux-90: the meeting invitation card in a message opened in a window of
 * its own ("Message window" in docs/02-architecture.md; approved screens
 * `msgw-invite-default`, `msgw-invite-accepted`, `msgw-invite-cancelled`,
 * `msgw-invite-narrow` and `msgw-invite-refused`). The stub bridge answers
 * with a synthetic invitation on `example.test`.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function setup(page: Page, kind: "request" | "cancel" = "request", refused = false) {
  await pinClock(page);
  await page.addInitScript(
    ([kind, refused]) => {
      window.__nomailerStubProps = { "calendar.scheduling": true };
      let status: string | null = null;
      let removed = false;
      let list: Record<string, unknown>[] = refused
        ? [{ id: 5, at: 500, accountId: 1, collectionId: 1, item: "event", action: "accept", objectId: 41, uid: "review@example.test", title: "Design review", start: null, organizer: "Organizer Example", reason: "other", open: true }]
        : [];
      window.__nomailerStubOverrides = {
        "calendar.loadInvitation": () => ({
          method: kind === "cancel" ? "CANCEL" : "REQUEST",
          title: "Design review",
          start: new Date(2026, 10, 27, 15, 0).getTime(),
          end: new Date(2026, 10, 27, 16, 0).getTime(),
          allDay: false, recurring: false, location: null, organizer: "Organizer Example", attendees: 3,
          canRespond: true, eventId: kind === "cancel" ? (removed ? null : 41) : status ? 41 : null, uid: "review@example.test",
          myStatus: status, freshness: kind === "cancel" ? "newer" : "same", changes: [], previous: null,
          recurrenceId: null, sequence: kind === "cancel" ? 1 : 0, accountId: 1,
        }),
        "calendar.respondInvitation": (_id: unknown, response: unknown) => {
          status = response === "accepted" ? "accepted" : null;
          if (response === "remove") removed = true;
          return { replyQueued: true };
        },
        listRefusedPimChanges: () => list,
        dismissRefusedPimChange: (_a: unknown, id: unknown) => {
          list = list.filter((r) => r.id !== id);
        },
      };
    },
    [kind, refused] as const,
  );
  await page.goto("/?window=message&email=1");
}

test("the message window shows the invitation card and Accept answers it", async ({ page }) => {
  await setup(page);
  const card = page.getByRole("region", { name: /invitation/i });
  await expect(card).toBeVisible();
  await expect(card.getByText("Design review")).toBeVisible();
  await expect(card.getByRole("button", { name: "Propose new time" })).toBeVisible();
  await card.getByRole("button", { name: "Accept" }).click();
  expect(await argsOf(page, "calendar.respondInvitation")).toEqual([[1, "accepted"]]);
  await expect(card.getByText(/saved to your calendar|sent to the organiser/i).first()).toBeVisible();
  // The window stays open: the message is still shown.
  await expect(page.getByRole("toolbar", { name: "Message actions" })).toBeVisible();
  expect(await argsOf(page, "closeMessageWindow")).toEqual([]);
});

test("a cancelled meeting is two compact rows with Remove from calendar", async ({ page }) => {
  await setup(page, "cancel");
  const card = page.getByRole("group", { name: "Meeting cancelled" }).or(page.getByRole("region", { name: "Meeting cancelled" }));
  await expect(card.getByText("Cancelled", { exact: true })).toBeVisible();
  await expect(card.getByText(/Cancelled by Organizer Example/)).toBeVisible();
  await expect(card.getByText(/Removing it sends nothing to Organizer Example/)).toBeVisible();
  // A space before the middle dot, as rendered text, not only in the DOM (card ux-126).
  expect(await card.locator(".cx-status").evaluate((e) => (e as HTMLElement).innerText)).toContain("Organizer Example · still in your calendar");
  // Two rows, not the full card: no organiser line, no invited count.
  expect((await card.boundingBox())!.height).toBeLessThan(110);
  await expect(card.getByText(/organiser\)|invited/)).toHaveCount(0);
  await card.getByRole("button", { name: "Remove from calendar" }).click();
  expect(await argsOf(page, "calendar.respondInvitation")).toEqual([[1, "remove"]]);
  await expect(card.getByText("Removed from your calendar.")).toBeVisible();
  await expect(card.getByRole("button", { name: "Remove from calendar" })).toHaveCount(0);
});

test("a refused answer shows its line in the message window and Dismiss removes it", async ({ page }) => {
  await setup(page, "request", true);
  const line = page.locator("[data-refused-answer]");
  await expect(line).toContainText("Your answer (Accept) was not saved");
  expect(await argsOf(page, "listRefusedPimChanges")).toEqual([[1]]);
  await line.getByRole("button", { name: "Dismiss" }).click();
  await expect(line).toHaveCount(0);
  expect(await argsOf(page, "dismissRefusedPimChange")).toEqual([[1, 5]]);
});

test("a change heard from the shell refreshes the card", async ({ page }) => {
  await setup(page);
  const card = page.getByRole("region", { name: /invitation/i });
  await expect(card.getByRole("button", { name: "Accept" })).toBeVisible();
  const before = (await argsOf(page, "calendar.loadInvitation")).length;
  await page.evaluate(() => window.__nomailerStub?.emit("onPimChanged", { accountId: 1, calendar: true, contacts: false }));
  await expect.poll(async () => (await argsOf(page, "calendar.loadInvitation")).length).toBeGreaterThan(before);
});

test("at 520 px the command bar keeps icons and a More menu, and the card stacks", async ({ page }) => {
  await page.setViewportSize({ width: 520, height: 760 });
  await setup(page);
  const bar = page.getByRole("toolbar", { name: "Message actions" });
  await expect(bar.getByRole("button", { name: "Reply all" })).toBeVisible();
  await expect(bar.getByRole("button", { name: "Print" })).toHaveCount(0);
  const box = await bar.boundingBox();
  expect(box!.height).toBeLessThan(50);
  expect(await bar.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await bar.getByRole("button", { name: "More" }).click();
  for (const name of ["Mark as unread", "Print", "Save as…"]) {
    await expect(page.getByRole("menuitem", { name })).toBeVisible();
  }
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Propose new time" })).toBeVisible();
  // Wide again: labels come back.
  await page.setViewportSize({ width: 860, height: 760 });
  await expect(bar.getByRole("button", { name: "Print" })).toBeVisible();
});
