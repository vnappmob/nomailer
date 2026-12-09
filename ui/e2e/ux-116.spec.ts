/**
 * Card ux-116: two founder-approved polish changes to the calendar's direct
 * manipulation (2026-12-09). The pending mark of an event waiting for the
 * queue shows only after two seconds; the resize handles show on hover and
 * while the event is dragged or resized, not for a mere selection. The week is
 * Mon 16 to Fri 20 November 2026 (the pinned clock is Wed 18).
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

async function setup(page: Page, pending: boolean) {
  await page.addInitScript((pend) => {
    const at = (day: number, hour: number) => new Date(2026, 10, day, hour, 0, 0).getTime();
    const occ = (eventId: number, title: string, day: number, from: number, to: number, allDay: boolean) => ({
      eventId,
      recurrenceId: null,
      start: at(day, from),
      end: at(day, to),
      allDay,
      title,
      location: null,
      calendarIds: [1],
      recurring: false,
      myStatus: null,
      status: null,
      pending: pend && !allDay,
    });
    window.__nomailerStubOverrides = {
      "calendar.listCalendars": [
        { id: 1, name: "Calendar", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false, canSchedule: true },
      ],
      "calendar.listOccurrences": [occ(21, "Team meeting", 18, 10, 11, false), occ(23, "Offsite", 19, 0, 24, true)],
    };
  }, pending);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: "Work week", exact: true }).click();
  await expect(page.locator(".event.timed", { hasText: "Team meeting" })).toBeVisible();
}

const handleOpacity = (page: Page, selector: string) =>
  page.locator(selector).first().evaluate((el) => getComputedStyle(el, "::after").opacity);

test("the pending mark shows only after two seconds", async ({ page }) => {
  await setup(page, true);
  const ev = page.locator(".event.timed", { hasText: "Team meeting" });
  await expect(ev).not.toHaveClass(/pending/);
  await page.clock.runFor(1500);
  await expect(ev).not.toHaveClass(/pending/);
  await page.clock.runFor(700);
  await expect(ev).toHaveClass(/pending/);
});

test("an event confirmed in time never shows the pending mark", async ({ page }) => {
  await setup(page, false);
  await page.clock.runFor(3000);
  await expect(page.locator(".event.timed", { hasText: "Team meeting" })).not.toHaveClass(/pending/);
});

test("the timed event's handles show on hover only, not when selected", async ({ page }) => {
  await setup(page, false);
  const ev = page.locator(".event.timed", { hasText: "Team meeting" });
  await ev.click();
  await expect(ev).toHaveClass(/selected/);
  await page.keyboard.press("Escape"); // closes the popover; the event stays selected
  await expect(page.locator(".scrim")).toHaveCount(0);
  await expect(ev).toHaveClass(/selected/);
  await page.mouse.move(5, 5);
  expect(await handleOpacity(page, ".event.timed .edge.bottom")).toBe("0");
  expect(await handleOpacity(page, ".event.timed .edge.top")).toBe("0");
  await ev.hover();
  expect(await handleOpacity(page, ".event.timed .edge.bottom")).toBe("1");
  // While the edge is dragged the handle stays, wherever the pointer is.
  const box = (await ev.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height - 3);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height + 20, { steps: 4 });
  await page.mouse.move(5, box.y + box.height + 20, { steps: 4 });
  expect(await handleOpacity(page, ".event.timed .edge.bottom")).toBe("1");
  await page.keyboard.press("Escape");
  await page.mouse.up();
});

test("the all-day bar's handles show on hover only, not when selected", async ({ page }) => {
  await setup(page, false);
  const bar = page.locator(".allday-event", { hasText: "Offsite" });
  await bar.click();
  await expect(bar).toHaveClass(/selected/);
  await page.keyboard.press("Escape");
  await expect(page.locator(".scrim")).toHaveCount(0);
  await expect(bar).toHaveClass(/selected/);
  await page.mouse.move(5, 5);
  expect(await handleOpacity(page, ".allday-event .hdl.l")).toBe("0");
  expect(await handleOpacity(page, ".allday-event .hdl.r")).toBe("0");
  await bar.hover();
  expect(await handleOpacity(page, ".allday-event .hdl.l")).toBe("1");
});
