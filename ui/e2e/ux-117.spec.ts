/**
 * Card ux-117: click and right-click on empty calendar time ("Selecting
 * empty time" in docs/02-architecture.md). A plain click selects the half
 * hour with a hint, Shift+click extends it within the day, typing or Enter
 * opens the title in place, Escape in the title gives the selection back, and
 * a right-click opens New event, New all-day event and New meeting under the
 * day. The all-day row selects days and Month selects a day cell the same way;
 * typing on a month cell starts an event at 09:00. A click never writes. The
 * week is Mon 16 to Fri 20 November 2026 (the pinned clock is Wed 18), 48 px
 * an hour; Month starts on Mon 26 October, so Thu 26 November is cell 31.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate((m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args), method);

const HOUR = 48;

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

/** Wed 18 Nov: "Team meeting" 10:00 to 11:00. `writable: false` makes every calendar read-only. */
async function setup(page: Page, view: "Work week" | "Month", writable = true) {
  await page.addInitScript((mayWrite) => {
    const at = (day: number, hour: number) => new Date(2026, 10, day, hour, 0, 0).getTime();
    window.__nomailerStubOverrides = {
      "calendar.listCalendars": [
        { id: 1, name: "Calendar", isDefault: true, isVisible: true, mayWrite, mayDelete: mayWrite, color: null, colorPending: false, canSchedule: true },
      ],
      "calendar.listOccurrences": [
        {
          eventId: 21,
          recurrenceId: null,
          start: at(18, 10),
          end: at(18, 11),
          allDay: false,
          title: "Team meeting",
          location: null,
          calendarIds: [1],
          recurring: false,
          myStatus: null,
          status: null,
          pending: false,
        },
      ],
      "calendar.loadEvent": () => ({
        eventId: 21,
        recurrenceId: null,
        calendarIds: [1],
        title: "Team meeting",
        description: "Synthetic notes",
        location: null,
        start: "2026-11-18T10:00:00",
        end: "2026-11-18T11:00:00",
        timeZone: null,
        allDay: false,
        recurring: false,
        repeat: null,
        repeatCustom: false,
        reminderMinutes: 15,
        participants: [],
        organizer: null,
        myStatus: null,
        mayWrite,
        mayDelete: mayWrite,
      }),
      "calendar.createEvent": 99,
    };
  }, writable);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: view, exact: true }).click();
  if (view === "Work week") await expect(page.locator(".event.timed", { hasText: "Team meeting" })).toBeVisible();
  else await expect(page.locator(".month .cell").first()).toBeVisible();
}

/** Client coordinates of a day column (0 is Monday) at an hour of the day. */
async function at(page: Page, column: number, hour: number) {
  const box = (await page.locator(".columns").boundingBox())!;
  const w = box.width / 5;
  return { x: box.x + w * column + w / 2, y: box.y + hour * HOUR };
}

/** The middle of a day of the all-day row (0 is Monday). */
async function adAt(page: Page, column: number) {
  const box = (await page.locator(".allday-items").boundingBox())!;
  const w = box.width / 5;
  return { x: box.x + w * column + w / 2, y: box.y + box.height / 2 };
}

/** A point low in a cell of Month, away from the day number. */
async function cell(page: Page, index: number) {
  const box = (await page.locator(".month .cell").nth(index).boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height - 10 };
}

const status = (page: Page) => page.locator("[data-key-status]").first();
const slot = (page: Page) => page.locator("[data-slot]");
const title = (page: Page) => page.getByRole("textbox", { name: "Event title" });
const menu = (page: Page) => page.getByRole("menu", { name: "New event" });

test("a click selects the half hour with a hint, typing opens the title in place and Enter saves", async ({ page }) => {
  await setup(page, "Work week");
  const p = await at(page, 3, 10.25);
  await page.mouse.click(p.x, p.y);
  await expect(slot(page)).toBeVisible();
  await expect(slot(page)).toHaveText("Type to add an event");
  await expect(page.locator(".scroll")).toBeFocused();
  await expect(status(page)).toHaveText(/Thursday.*19.*10:00.* to 10:30.*, empty\. Type to add an event, or press Enter\./);
  expect(await calls(page)).not.toContain("calendar.createEvent");
  await expect(page.locator("[data-new-block]")).toHaveCount(0);
  // A second click on the selection changes nothing.
  await page.mouse.click(p.x, p.y + 8);
  await expect(slot(page)).toHaveText("Type to add an event");
  await page.keyboard.type("Call Duc");
  await expect(title(page)).toHaveValue("Call Duc");
  await expect(page.locator(".strip").getByRole("button", { name: "More options" })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({
    title: "Call Duc",
    start: "2026-11-19T10:00:00",
    end: "2026-11-19T10:30:00",
    allDay: false,
  });
});

test("arrows go on from a clicked slot; Escape clears it; a click on an event clears it", async ({ page }) => {
  await setup(page, "Work week");
  const p = await at(page, 3, 10.25);
  await page.mouse.click(p.x, p.y);
  await page.keyboard.press("ArrowDown");
  await expect(status(page)).toHaveText(/10:30.* to 11:00/);
  await page.keyboard.press("Escape");
  await expect(slot(page)).toHaveCount(0);
  await page.mouse.click(p.x, p.y);
  await expect(slot(page)).toBeVisible();
  await page.locator(".event.timed", { hasText: "Team meeting" }).click();
  await expect(slot(page)).toHaveCount(0);
});

test("Shift+click extends the slot within the day; Enter opens the title for the range; Escape gives the range back", async ({ page }) => {
  await setup(page, "Work week");
  const a = await at(page, 3, 10.25);
  const b = await at(page, 3, 11.25);
  await page.mouse.click(a.x, a.y);
  await page.keyboard.down("Shift");
  await page.mouse.click(b.x, b.y);
  await page.keyboard.up("Shift");
  await expect(slot(page)).toHaveText("Type to add an event · 1 h 30 min");
  // Shift+click on another day only moves the selection there.
  const other = await at(page, 1, 15.25);
  await page.keyboard.down("Shift");
  await page.mouse.click(other.x, other.y);
  await page.keyboard.up("Shift");
  await expect(status(page)).toHaveText(/Tuesday.*17.*10:00.* to 11:30/);
  await page.mouse.click(a.x, a.y);
  await page.keyboard.down("Shift");
  await page.mouse.click(b.x, b.y);
  await page.keyboard.up("Shift");
  await page.keyboard.press("Enter");
  await expect(title(page)).toBeFocused();
  await expect(slot(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(title(page)).toHaveCount(0);
  await expect(slot(page)).toHaveText("Type to add an event · 1 h 30 min");
  await expect(page.locator(".scroll")).toBeFocused();
  expect(await calls(page)).not.toContain("calendar.createEvent");
});

test("right-click on empty time selects the slot and opens the menu with the day; New event opens the title", async ({ page }) => {
  await setup(page, "Work week");
  const p = await at(page, 3, 12.6);
  await page.mouse.click(p.x, p.y, { button: "right" });
  await expect(menu(page)).toBeVisible();
  await expect(slot(page)).toBeVisible();
  await expect(menu(page).locator(".heading")).toHaveText(/Thursday.*19/);
  const items = menu(page).getByRole("menuitem");
  await expect(items).toHaveCount(3);
  await expect(items.nth(0)).toHaveText(/New event at 12:30.*↩/);
  await expect(items.nth(1)).toHaveText("New all-day event");
  await expect(items.nth(2)).toHaveText("New meeting");
  await items.nth(0).click();
  await expect(menu(page)).toHaveCount(0);
  await expect(title(page)).toBeFocused();
  await title(page).fill("Lunch");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({ start: "2026-11-19T12:30:00", end: "2026-11-19T13:00:00", allDay: false });
});

test("right-click inside a range keeps it and names it; outside it selects a new slot", async ({ page }) => {
  await setup(page, "Work week");
  const a = await at(page, 3, 10.25);
  const b = await at(page, 3, 11.25);
  await page.mouse.click(a.x, a.y);
  await page.keyboard.down("Shift");
  await page.mouse.click(b.x, b.y);
  await page.keyboard.up("Shift");
  const inside = await at(page, 3, 10.9);
  await page.mouse.click(inside.x, inside.y, { button: "right" });
  await expect(menu(page).locator(".heading")).toHaveText(/Thu.*19.*10:00.*11:30/);
  await expect(menu(page).getByRole("menuitem").first()).toHaveText(/New event 10:00.*11:30/);
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(slot(page)).toHaveText("Type to add an event · 1 h 30 min");
  const outside = await at(page, 3, 13.25);
  await page.mouse.click(outside.x, outside.y, { button: "right" });
  await expect(menu(page).getByRole("menuitem").first()).toHaveText(/New event at (13|01):00/);
  await expect(slot(page)).toHaveText("Type to add an event");
});

test("Shift+F10 on the selection opens the same menu; New meeting opens the editor with the attendees focused", async ({ page }) => {
  await setup(page, "Work week");
  const p = await at(page, 3, 10.25);
  await page.mouse.click(p.x, p.y);
  await page.keyboard.press("Shift+F10");
  await expect(menu(page)).toBeVisible();
  await menu(page).getByRole("menuitem", { name: "New meeting" }).click();
  await expect(page.locator("#event-attendees")).toBeFocused();
  expect(await calls(page)).not.toContain("calendar.createEvent");
});

test("New all-day event in the time grid's menu opens a bar in the all-day row for that day", async ({ page }) => {
  await setup(page, "Work week");
  const p = await at(page, 3, 10.25);
  await page.mouse.click(p.x, p.y, { button: "right" });
  await menu(page).getByRole("menuitem", { name: "New all-day event" }).click();
  await expect(title(page)).toBeFocused();
  await title(page).fill("Inventory");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({ title: "Inventory", allDay: true });
});

test("the all-day row: a click selects the day, Shift+click a range, typing opens the bar, the menu leads with New all-day event", async ({ page }) => {
  await setup(page, "Work week");
  const thu = await adAt(page, 3);
  await page.mouse.click(thu.x, thu.y);
  const sel = page.locator("[data-adsel]");
  await expect(sel).toHaveText("Type to add an all-day event");
  await expect(slot(page)).toHaveCount(0);
  const fri = await adAt(page, 4);
  await page.keyboard.down("Shift");
  await page.mouse.click(fri.x, fri.y);
  await page.keyboard.up("Shift");
  await page.mouse.click(fri.x, fri.y, { button: "right" });
  const items = menu(page).getByRole("menuitem");
  await expect(items.nth(0)).toHaveText(/New all-day event.*↩/);
  await expect(items.nth(1)).toHaveText(/New event at 09:00/);
  await expect(menu(page).locator(".heading")).toHaveText(/Thu.*19.*Fri.*20/);
  await page.keyboard.press("Escape");
  await page.keyboard.type("Off site");
  await expect(title(page)).toHaveValue("Off site");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({
    title: "Off site",
    start: "2026-11-19T00:00:00",
    end: "2026-11-21T00:00:00",
    allDay: true,
  });
});

test("Month: a click selects the day cell, typing starts an event at 09:00, Escape gives the cell back", async ({ page }) => {
  await setup(page, "Month");
  const p = await cell(page, 31);
  await page.mouse.click(p.x, p.y);
  const c = page.locator(".month .cell").nth(31);
  await expect(c).toHaveClass(/\bsel\b/);
  await expect(c.locator(".mhint")).toHaveText("Type to add an event");
  await expect(status(page)).toHaveText(/Thursday.*26.*, empty/);
  expect(await calls(page)).not.toContain("calendar.createEvent");
  await page.keyboard.press("ArrowRight");
  await expect(page.locator(".month .cell").nth(32)).toHaveClass(/\bsel\b/);
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("R");
  await expect(title(page)).toHaveValue("R");
  await page.keyboard.press("Escape");
  await expect(title(page)).toHaveCount(0);
  await expect(c).toHaveClass(/\bsel\b/);
  await page.keyboard.type("Run club");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({
    title: "Run club",
    start: "2026-11-26T09:00:00",
    end: "2026-11-26T09:30:00",
    allDay: false,
  });
});

test("Month: right-click opens New event (09:00), New all-day event and New meeting under the day", async ({ page }) => {
  await setup(page, "Month");
  const p = await cell(page, 31);
  await page.mouse.click(p.x, p.y, { button: "right" });
  await expect(page.locator(".month .cell").nth(31)).toHaveClass(/\bsel\b/);
  await expect(menu(page).locator(".heading")).toHaveText(/Thursday.*26/);
  const items = menu(page).getByRole("menuitem");
  await expect(items).toHaveCount(3);
  await expect(items.nth(0)).toHaveText(/New event.*09:00.*↩/);
  await items.nth(1).click();
  await expect(title(page)).toBeFocused();
  await title(page).fill("Holiday");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({ title: "Holiday", start: "2026-11-26T00:00:00", end: "2026-11-27T00:00:00", allDay: true });
});

test("read-only calendars: a click still selects without a hint, typing starts nothing, the menu rows are disabled", async ({ page }) => {
  await setup(page, "Work week", false);
  const p = await at(page, 3, 10.25);
  await page.mouse.click(p.x, p.y);
  await expect(slot(page)).toBeVisible();
  await expect(slot(page)).toHaveText("");
  await page.keyboard.press("x");
  await page.keyboard.press("Enter");
  await expect(title(page)).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.mouse.click(p.x, p.y, { button: "right" });
  await expect(menu(page).locator(".heading")).toHaveText(/Read-only calendars/);
  for (const item of await menu(page).getByRole("menuitem").all()) await expect(item).toBeDisabled();
});
