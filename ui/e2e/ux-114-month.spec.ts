/**
 * Card ux-114, slice 2: direct manipulation in Month and in the all-day row of
 * the time grid ("Moving, copying, resizing and creating by dragging" in
 * docs/02-architecture.md): drag an event to another day (it keeps its time of
 * day or its length), Option-drag to copy, drag across days on empty space to
 * make an all-day event with its title typed in place, and in the all-day row
 * create by dragging, extend or shorten by the left and right edges, and move.
 * Month shows November 2026 from Mon 26 October (cell 6 is Sun 1 Nov, so Nov d
 * is cell 5 + d); the work week is Mon 16 to Fri 20 (the pinned clock is Wed 18).
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate((m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args), method);

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

/**
 * Wed 18 Nov: "Team meeting" 10:00 to 11:00 in Calendar; Tue 17 Nov: "Client visit" 14:00 to 15:00 in the
 * read-only Shared; Tue 17 to Wed 18: the all-day "Off site"; Thu 19: the recurring "Stand-up" 09:00 to 09:30.
 */
async function setup(page: Page, view: "Month" | "Work week", options: { meeting?: boolean } = {}) {
  await page.addInitScript((meeting) => {
    const at = (day: number, hour: number, minute = 0) => new Date(2026, 10, day, hour, minute, 0).getTime();
    const occ = (eventId: number, title: string, calendarId: number, start: number, end: number, extra = {}) => ({
      eventId,
      recurrenceId: null,
      start,
      end,
      allDay: false,
      title,
      location: null,
      calendarIds: [calendarId],
      recurring: false,
      myStatus: null,
      status: null,
      pending: false,
      ...extra,
    });
    const cal = (id: number, name: string, mayWrite: boolean, isDefault: boolean) => ({
      id,
      name,
      isDefault,
      isVisible: true,
      mayWrite,
      mayDelete: mayWrite,
      color: null,
      colorPending: false,
      canSchedule: true,
    });
    const pad = (n: number) => String(n).padStart(2, "0");
    const full = (eventId: number, title: string, calendarId: number, start: string, end: string, extra = {}) => ({
      eventId,
      recurrenceId: null,
      calendarIds: [calendarId],
      title,
      description: "Synthetic notes",
      location: null,
      start,
      end,
      timeZone: null,
      allDay: false,
      recurring: false,
      repeat: null,
      repeatCustom: false,
      reminderMinutes: 15,
      participants: [],
      organizer: null,
      myStatus: null,
      mayWrite: calendarId === 1,
      mayDelete: calendarId === 1,
      ...extra,
    });
    const day = (d: number, h: number) => `2026-11-${pad(d)}T${pad(h)}:00:00`;
    const events: Record<number, ReturnType<typeof full>> = {
      21: full(21, "Team meeting", 1, day(18, 10), day(18, 11), meeting ? { canNotify: true, isOrganizer: true, attendees: [{ email: "lan@example.test", name: "Lan", status: "needs-action" }] } : {}),
      22: full(22, "Client visit", 2, day(17, 14), day(17, 15)),
      23: full(23, "Stand-up", 1, day(19, 9), day(19, 9), { recurring: true }),
      31: full(31, "Off site", 1, day(17, 0), day(19, 0), { allDay: true, reminderMinutes: null }),
    };
    events[23]!.end = "2026-11-19T09:30:00";
    const times: Record<number, { start: string; end: string }> = {};
    window.__nomailerStubOverrides = {
      "calendar.updateEvent": (id: unknown, _r: unknown, _s: unknown, fields: { start: string; end: string }) => {
        times[Number(id)] = { start: fields.start, end: fields.end };
      },
      "calendar.listCalendars": [cal(1, "Calendar", true, true), cal(2, "Shared", false, false)],
      "calendar.listOccurrences": [
        occ(21, "Team meeting", 1, at(18, 10), at(18, 11)),
        occ(22, "Client visit", 2, at(17, 14), at(17, 15)),
        occ(23, "Stand-up", 1, at(19, 9), at(19, 9, 30), { recurring: true, recurrenceId: "2026-11-19T09:00:00" }),
        occ(31, "Off site", 1, at(17, 0), at(19, 0), { allDay: true }),
      ],
      "calendar.loadEvent": (id: unknown) => ({ ...events[Number(id)], ...times[Number(id)] }),
      "calendar.createEvent": 99,
    };
  }, options.meeting ?? false);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: view, exact: true }).click();
}

/** The middle of a cell of Month (0 is Mon 26 Oct) and its box. */
async function cell(page: Page, index: number) {
  const box = (await page.locator(".month .cell").nth(index).boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height - 12, box };
}

/** An empty spot low in a cell, away from its events. */
const chip = (page: Page, text: string) => page.locator(".month .event:not(.landing)", { hasText: text });

async function dragFrom(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 1, from.y + 6, { steps: 2 });
  await page.mouse.move(to.x, to.y, { steps: 8 });
}

const copyModifier = (page: Page) => page.evaluate(() => (/Mac/.test(navigator.platform) ? "Alt" : "Control"));

/** The middle of a column of the all-day row of the work week (0 is Monday). */
async function adAt(page: Page, column: number, dy = 10) {
  const box = (await page.locator(".allday-items").boundingBox())!;
  const w = box.width / 5;
  return { x: box.x + w * column + w / 2, y: box.y + dy };
}

test("Month: dragging an event to another day shows a ghost, the target day and a label, and moves it keeping its time", async ({ page }) => {
  await setup(page, "Month");
  const ev = chip(page, "Team meeting");
  const box = (await ev.boundingBox())!;
  const to = await cell(page, 25);
  await dragFrom(page, { x: box.x + 20, y: box.y + box.height / 2 }, to);
  await expect(page.locator(".month .cell.drop")).toHaveCount(1);
  await expect(page.locator(".month .event.landing")).toContainText("Team meeting");
  await expect(page.locator(".month .event.ghosted")).toHaveCount(1);
  await expect(page.locator(".drag-tip")).toContainText("Same time, 2 days later");
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([21, null, 2 * 86_400, false]);
  await expect(page.getByRole("status").filter({ hasText: /Moved “Team meeting” to/ })).toBeVisible();
  await page.keyboard.press("ControlOrMeta+z");
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.moveEvent"))[1]![2]).toBe(-2 * 86_400);
});

test("Month: dropping on the same day does nothing; a click still selects and a double-click still opens", async ({ page }) => {
  await setup(page, "Month");
  const ev = chip(page, "Team meeting");
  const box = (await ev.boundingBox())!;
  await dragFrom(page, { x: box.x + 20, y: box.y + box.height / 2 }, { x: box.x + 40, y: box.y + box.height / 2 + 4 });
  await page.mouse.up();
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  await ev.click();
  await expect(page.locator(".popover")).toBeVisible();
  await page.keyboard.press("Escape");
  await ev.dispatchEvent("dblclick");
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("Month: Escape and releasing outside the grid write nothing", async ({ page }) => {
  await setup(page, "Month");
  const box = (await chip(page, "Team meeting").boundingBox())!;
  const from = { x: box.x + 20, y: box.y + box.height / 2 };
  await dragFrom(page, from, await cell(page, 25));
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".month .event.landing")).toHaveCount(0);
  await dragFrom(page, from, await cell(page, 25));
  await page.mouse.move(2, 2);
  await expect(page.locator(".drag-tip")).toContainText("Release to cancel");
  await page.mouse.up();
  expect(await calls(page)).not.toContain("calendar.moveEvent");
});

test("Month: a multi-day all-day event keeps its length and lands on all the days it covers", async ({ page }) => {
  await setup(page, "Month");
  const box = (await chip(page, "Off site").first().boundingBox())!;
  await dragFrom(page, { x: box.x + 20, y: box.y + box.height / 2 }, await cell(page, 24));
  await expect(page.locator(".month .cell.drop")).toHaveCount(2);
  await expect(page.locator(".drag-tip")).toContainText("Same length, 2 days later");
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([31, null, 2 * 86_400, false]);
  await expect(page.getByRole("status").filter({ hasText: /Moved “Off site” to/ })).toBeVisible();
});

test("Month: one occurrence of a recurring event moves alone and the notice says so", async ({ page }) => {
  await setup(page, "Month");
  const box = (await chip(page, "Stand-up").boundingBox())!;
  await dragFrom(page, { x: box.x + 20, y: box.y + box.height / 2 }, await cell(page, 26));
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([23, "2026-11-19T09:00:00", 2 * 86_400, false]);
  await expect(page.getByRole("status").filter({ hasText: "Moved this “Stand-up” only" })).toBeVisible();
  expect(await calls(page)).not.toContain("calendar.updateEvent");
});

test("Month: Option-drag (Ctrl outside macOS) copies, an all-day event stays all day, Undo deletes the copy", async ({ page }) => {
  await setup(page, "Month");
  const key = await copyModifier(page);
  const box = (await chip(page, "Off site").first().boundingBox())!;
  await page.keyboard.down(key);
  await dragFrom(page, { x: box.x + 20, y: box.y + box.height / 2 }, await cell(page, 27));
  await expect(page.locator(".drag-tip")).toContainText("Copy ·");
  await expect(page.locator(".month .event.ghosted")).toHaveCount(0);
  await page.mouse.up();
  await page.keyboard.up(key);
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create![2]).toMatchObject({ title: "Off site", start: "2026-11-22T00:00:00", end: "2026-11-24T00:00:00", allDay: true, timeZone: null, repeat: null });
  await expect(page.getByRole("status").filter({ hasText: /Copied “Off site” to/ })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.deleteEvent")).toEqual([[99, null, "series", false]]);
});

test("Month: a read-only calendar's event cannot be moved, says why, and can be copied out", async ({ page }) => {
  await setup(page, "Month");
  const box = (await chip(page, "Client visit").boundingBox())!;
  const from = { x: box.x + 20, y: box.y + box.height / 2 };
  await dragFrom(page, from, await cell(page, 25));
  await expect(page.locator(".drag-tip")).toContainText("Can't move: Shared is read-only.");
  await expect(page.locator(".drag-tip")).toContainText("makes a copy in your calendar");
  await expect(page.locator(".month .event.landing")).toHaveCount(0);
  await page.mouse.up();
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  expect(await calls(page)).not.toContain("calendar.createEvent");
  const key = await copyModifier(page);
  await page.keyboard.down(key);
  await dragFrom(page, from, await cell(page, 25));
  await page.mouse.up();
  await page.keyboard.up(key);
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![1]).toBe(1);
});

test("Month: a meeting the user organises asks Send the update? with the new and old days; Cancel writes nothing", async ({ page }) => {
  await setup(page, "Month", { meeting: true });
  const box = (await chip(page, "Team meeting").boundingBox())!;
  await dragFrom(page, { x: box.x + 20, y: box.y + box.height / 2 }, await cell(page, 25));
  await page.mouse.up();
  const dialog = page.getByRole("dialog", { name: "Send the update?" });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator(".was")).toContainText("20");
  await expect(dialog.locator(".was s")).toContainText("18");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(await calls(page)).not.toContain("calendar.moveEvent");
});

test("Month: dragging across days on empty space makes an all-day event, the title is typed in the bar and Enter saves", async ({ page }) => {
  await setup(page, "Month");
  await dragFrom(page, await cell(page, 14), await cell(page, 16));
  await expect(page.locator(".month .cell.pick")).toHaveCount(3);
  await expect(page.locator(".drag-tip")).toContainText("3 days · all day");
  await expect(page.locator("[data-new-block]")).toHaveCount(1);
  await page.mouse.up();
  const title = page.getByRole("textbox", { name: "Event title" });
  await expect(title).toBeFocused();
  await expect(page.locator(".strip").getByRole("button", { name: "More options" })).toBeVisible();
  expect(await calls(page)).not.toContain("calendar.createEvent");
  await title.fill("Warehouse audit");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create![0]).toBe(1);
  expect(create![1]).toBe(1);
  expect(create![2]).toMatchObject({ title: "Warehouse audit", start: "2026-11-09T00:00:00", end: "2026-11-12T00:00:00", allDay: true, timeZone: null });
  await expect(page.getByRole("status").filter({ hasText: "Event created" })).toBeVisible();
});

test("Month: dragging backwards across weeks covers the days in between; More options opens the editor, saving nothing", async ({ page }) => {
  await setup(page, "Month");
  await dragFrom(page, await cell(page, 16), await cell(page, 12));
  await expect(page.locator(".month .cell.pick")).toHaveCount(5);
  await expect(page.locator("[data-new-block]")).toHaveCount(2);
  await page.mouse.up();
  await page.getByRole("textbox", { name: "Event title" }).fill("Stock take");
  await page.locator(".strip").getByRole("button", { name: "More options" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Stock take");
  expect(await calls(page)).not.toContain("calendar.createEvent");
});

test("Month: a drag inside one cell, Enter on an empty title and Escape make nothing", async ({ page }) => {
  await setup(page, "Month");
  const c = await cell(page, 14);
  await dragFrom(page, c, { x: c.x + 20, y: c.y });
  await page.mouse.up();
  await expect(page.locator("[data-new-block]")).toHaveCount(0);
  await dragFrom(page, await cell(page, 14), await cell(page, 15));
  await page.mouse.up();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("textbox", { name: "Event title" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-new-block]")).toHaveCount(0);
  expect(await calls(page)).not.toContain("calendar.createEvent");
  const p = await cell(page, 15);
  await page.mouse.dblclick(p.x, p.y);
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("All-day row: dragging on empty space makes an all-day event over the days covered", async ({ page }) => {
  await setup(page, "Work week");
  await dragFrom(page, await adAt(page, 3), await adAt(page, 4));
  await expect(page.locator(".drag-tip")).toContainText("2 days · all day");
  await expect(page.locator(".adnew")).toHaveCount(1);
  await page.mouse.up();
  const title = page.getByRole("textbox", { name: "Event title" });
  await expect(title).toBeFocused();
  await title.fill("Conference");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({ title: "Conference", start: "2026-11-19T00:00:00", end: "2026-11-21T00:00:00", allDay: true });
});

test("All-day row: a drag inside one day makes nothing; a double-click still makes a one-day event", async ({ page }) => {
  await setup(page, "Work week");
  const p = await adAt(page, 3);
  await dragFrom(page, p, { x: p.x + 10, y: p.y });
  await page.mouse.up();
  await expect(page.locator(".adnew")).toHaveCount(0);
  await page.mouse.dblclick(p.x, p.y);
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("All-day row: the right edge extends by days with a live label; Undo puts it back", async ({ page }) => {
  await setup(page, "Work week");
  const bar = page.locator(".allday-event", { hasText: "Off site" });
  await bar.hover();
  const box = (await bar.boundingBox())!;
  const grab = { x: box.x + box.width - 3, y: box.y + box.height / 2 };
  await page.mouse.move(grab.x, grab.y);
  await page.mouse.down();
  const to = await adAt(page, 3, box.y - (await page.locator(".allday-items").boundingBox())!.y + box.height / 2);
  await page.mouse.move(grab.x + 5, grab.y, { steps: 2 });
  await page.mouse.move(to.x, to.y, { steps: 8 });
  await expect(page.locator(".drag-tip")).toContainText("3 days (was 2)");
  await expect(page.locator(".ad-ghost")).toBeVisible();
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(1);
  const [update] = await argsOf(page, "calendar.updateEvent");
  expect(update![0]).toBe(31);
  expect(update![3]).toMatchObject({ start: "2026-11-17T00:00:00", end: "2026-11-20T00:00:00", allDay: true });
  await expect(page.getByRole("status").filter({ hasText: /Changed “Off site” to/ })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.updateEvent"))[1]![3]).toMatchObject({ start: "2026-11-17T00:00:00", end: "2026-11-19T00:00:00" });
});

test("All-day row: the left edge changes the first day and keeps the last; a bar keeps at least one day", async ({ page }) => {
  await setup(page, "Work week");
  const bar = page.locator(".allday-event", { hasText: "Off site" });
  await bar.hover();
  const box = (await bar.boundingBox())!;
  const rowY = box.y + box.height / 2;
  const grab = { x: box.x + 3, y: rowY };
  await page.mouse.move(grab.x, grab.y);
  await page.mouse.down();
  await page.mouse.move(grab.x - 5, grab.y, { steps: 2 });
  await page.mouse.move((await adAt(page, 0)).x, rowY, { steps: 8 });
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![3]).toMatchObject({ start: "2026-11-16T00:00:00", end: "2026-11-19T00:00:00" });
});

test("All-day row: dragging the right edge back past the first day stops at one day", async ({ page }) => {
  await setup(page, "Work week");
  const bar = page.locator(".allday-event", { hasText: "Off site" });
  await bar.hover();
  const box = (await bar.boundingBox())!;
  const grab = { x: box.x + box.width - 3, y: box.y + box.height / 2 };
  await page.mouse.move(grab.x, grab.y);
  await page.mouse.down();
  await page.mouse.move(grab.x - 5, grab.y, { steps: 2 });
  await page.mouse.move((await adAt(page, 0)).x, grab.y, { steps: 8 });
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![3]).toMatchObject({ start: "2026-11-17T00:00:00", end: "2026-11-18T00:00:00" });
});

test("All-day row: dragging the bar moves it by days with a ghost; Undo moves it back; a click still selects", async ({ page }) => {
  await setup(page, "Work week");
  const bar = page.locator(".allday-event", { hasText: "Off site" });
  const box = (await bar.boundingBox())!;
  const from = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  const w = (await page.locator(".allday-items").boundingBox())!.width / 5;
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 5, from.y, { steps: 2 });
  await page.mouse.move(from.x + 2 * w, from.y, { steps: 8 });
  await expect(page.locator(".ad-ghost")).toBeVisible();
  await expect(page.locator(".drag-tip")).toContainText("Same length, 2 days later");
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([31, null, 2 * 86_400, false]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.moveEvent"))[1]![2]).toBe(-2 * 86_400);
  await bar.click();
  await expect(page.locator(".popover")).toBeVisible();
});

test("All-day row: Option-drag copies the bar and Escape puts it back with nothing written", async ({ page }) => {
  await setup(page, "Work week");
  const bar = page.locator(".allday-event", { hasText: "Off site" });
  const box = (await bar.boundingBox())!;
  const from = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  const w = (await page.locator(".allday-items").boundingBox())!.width / 5;
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 5, from.y, { steps: 2 });
  await page.mouse.move(from.x + 2 * w, from.y, { steps: 8 });
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".ad-ghost")).toHaveCount(0);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  const key = await copyModifier(page);
  await page.keyboard.down(key);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 5, from.y, { steps: 2 });
  await page.mouse.move(from.x + 2 * w, from.y, { steps: 8 });
  await expect(page.locator(".copy-clone")).toBeVisible();
  await page.mouse.up();
  await page.keyboard.up(key);
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({ title: "Off site", start: "2026-11-19T00:00:00", end: "2026-11-21T00:00:00", allDay: true });
  expect(await calls(page)).not.toContain("calendar.moveEvent");
});

test("All-day row: an event of a read-only calendar has no edges and cannot be moved", async ({ page }) => {
  await page.addInitScript(() => {
    const at = (day: number) => new Date(2026, 10, day, 0, 0, 0).getTime();
    window.__nomailerStubOverrides = {
      "calendar.listCalendars": [
        { id: 1, name: "Calendar", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false, canSchedule: true },
        { id: 2, name: "Holidays", isDefault: false, isVisible: true, mayWrite: false, mayDelete: false, color: null, colorPending: false, canSchedule: false },
      ],
      "calendar.listOccurrences": [
        { eventId: 41, recurrenceId: null, start: at(18), end: at(19), allDay: true, title: "Public holiday", location: null, calendarIds: [2], recurring: false, myStatus: null, status: null, pending: false },
      ],
    };
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: "Work week", exact: true }).click();
  const bar = page.locator(".allday-event", { hasText: "Public holiday" });
  await expect(bar.locator(".hdl")).toHaveCount(0);
  const box = (await bar.boundingBox())!;
  const w = (await page.locator(".allday-items").boundingBox())!.width / 5;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 5, box.y + box.height / 2, { steps: 2 });
  await page.mouse.move(box.x + box.width / 2 + w, box.y + box.height / 2, { steps: 6 });
  await expect(page.locator(".drag-tip")).toContainText("Can't move: Holidays is read-only.");
  await page.mouse.up();
  expect(await calls(page)).not.toContain("calendar.moveEvent");
});
