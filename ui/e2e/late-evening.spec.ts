/**
 * The date fields and the proposal form near midnight: the clock is frozen at
 * 23:10 local time, when "the next half hour" and "two days ahead" cross
 * midnight. These failed every evening after about 23:00 until the clock was
 * part of the test.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

test.use({ locale: "en-GB", timezoneId: "Asia/Ho_Chi_Minh" });

const LATE = new Date("2026-11-22T23:10:00+07:00");

async function newEvent(page: Page) {
  await page.clock.install({ time: LATE });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /New event/ }).first().click();
  return page.getByRole("dialog", { name: "New event" });
}

test("a typed date is read at 23:10, and the end moves with the start", async ({ page }) => {
  const dialog = await newEvent(page);
  const start = dialog.getByRole("combobox", { name: "Start date" });
  const end = dialog.getByRole("combobox", { name: "End date" });
  await start.fill("30/11/2026");
  await start.press("Tab");
  await expect(start).toHaveValue(/30 Nov 2026/);
  // The new event is 23:30 to 00:00; moving the start keeps that length, so
  // the end is on the next day. That is correct, not a date-parsing error.
  await expect(end).toHaveValue(/1 Dec 2026/);
  await expect(dialog.getByRole("combobox", { name: "End time" })).toHaveValue("00:00");
});

test("a new time is proposed at 23:10", async ({ page }) => {
  await page.clock.install({ time: LATE });
  await page.addInitScript(() => {
    window.__nomailerStubProps = { hasComposerWindow: false, "calendar.scheduling": true };
    const start = Math.ceil((Date.now() + 2 * 86_400_000) / 300_000) * 300_000;
    window.__nomailerStubOverrides = {
      "calendar.loadInvitation": () => ({
        method: "REQUEST", title: "Design review", start, end: start + 3_600_000, allDay: false,
        recurring: false, location: "Meeting room 2", organizer: "organizer@example.test",
        attendees: 3, canRespond: true, eventId: null, myStatus: "needs-action",
      }),
      "calendar.respondInvitation": () => ({ replyQueued: true }),
    };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  const card = page.getByRole("region", { name: "Meeting invitation" });
  await card.getByRole("button", { name: "Propose new time" }).click();
  await card.getByRole("button", { name: "Send proposal" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.proposeTime");
});
