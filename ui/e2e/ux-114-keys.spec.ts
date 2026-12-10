/**
 * Card ux-114, slice 3: the keyboard equivalents of direct manipulation on
 * the calendar ("Keys" in docs/02-architecture.md): Option+Up and Down move
 * the focused event 15 minutes (a week in Month), Cmd+Option+Left and Right a
 * day (Ctrl+Alt outside macOS; Option+Left and Right keep changing the
 * period), Shift+Option+Up and Down change the end, a run of key presses is
 * saved once after a pause or when the focus leaves, Escape puts the event
 * back, the arrow keys move between events and a cursor over free time,
 * and a screen reader hears the new time. The week is Mon 16 to Fri 20
 * November 2026 (the pinned clock is Wed 18), 48 px an hour; Month shows
 * November 2026 from Mon 26 October.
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

const isMac = (page: Page) => page.evaluate(() => /Mac/.test(navigator.platform));
/** The key that moves by a day: Cmd+Option (Ctrl+Alt outside macOS) with Left or Right. */
const dayKey = async (page: Page, arrow: "ArrowLeft" | "ArrowRight") => `${(await isMac(page)) ? "Meta" : "Control"}+Alt+${arrow}`;

const timed = (page: Page, text: string) => page.locator(".event.timed", { hasText: text });
const status = (page: Page) => page.locator("[data-key-status]");

test("Option+Down twice shows the pending move at once and saves one move after a pause, with one Undo", async ({ page }) => {
  await setup(page, "Work week");
  const ev = timed(page, "Team meeting");
  const top = (await ev.boundingBox())!.y;
  await ev.focus();
  await page.keyboard.press("Alt+ArrowDown");
  await page.keyboard.press("Alt+ArrowDown");
  // Drawn at once, nothing written yet.
  await expect(page.locator(".ghost")).toBeVisible();
  await expect(page.locator("[data-key-hint]")).toContainText("Moving “Team meeting”");
  await expect(page.locator(".drag-tip")).toContainText("Saved when you stop");
  await expect(page.locator(".mark")).toHaveCount(2);
  expect(Math.round((await ev.boundingBox())!.y - top)).toBe(24);
  await expect(status(page)).toHaveText(/Team meeting, Wednesday 10:30.* to 11:30/);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  await expect.poll(() => argsOf(page, "calendar.moveEvent"), { timeout: 4000 }).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([21, null, 1800, false]);
  await expect(page.locator("[data-key-hint]")).toHaveCount(0);
  await expect(page.getByRole("status").filter({ hasText: /Moved “Team meeting” to/ })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.moveEvent"))[1]![2]).toBe(-1800);
});

test("the day keys move a day, Option+Left and Right still change the period", async ({ page }) => {
  await setup(page, "Work week");
  const ev = timed(page, "Team meeting");
  await ev.focus();
  await page.keyboard.press(await dayKey(page, "ArrowRight"));
  await expect(status(page)).toHaveText(/Team meeting, Thursday 10:00.* to 11:00/);
  await page.keyboard.press("Alt+ArrowUp");
  await expect.poll(() => argsOf(page, "calendar.moveEvent"), { timeout: 4000 }).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([21, null, 86_400 - 900, false]);
  await expect(page.getByRole("status").filter({ hasText: /Moved “Team meeting” to/ })).toBeVisible();
  // The week did not change: Option+Right is the next-week key and moves nothing.
  const before = await page.locator(".dayhead .num").allTextContents();
  await page.locator(".view").click({ position: { x: 5, y: 5 } });
  await page.keyboard.press("Alt+ArrowRight");
  await expect.poll(() => page.locator(".dayhead .num").allTextContents()).not.toEqual(before);
  expect(await argsOf(page, "calendar.moveEvent")).toHaveLength(1);
});

test("Shift+Option+Down changes the end by 15 minutes; with a move it is one change of length", async ({ page }) => {
  await setup(page, "Work week");
  const ev = timed(page, "Team meeting");
  await ev.focus();
  await page.keyboard.press("Shift+Alt+ArrowDown");
  await page.keyboard.press("Shift+Alt+ArrowDown");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(status(page)).toHaveText(/Team meeting, Wednesday 09:45.* to 11:15/);
  await expect.poll(() => argsOf(page, "calendar.updateEvent"), { timeout: 4000 }).toHaveLength(1);
  expect(await argsOf(page, "calendar.moveEvent")).toHaveLength(0);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![3]).toMatchObject({ start: "2026-11-18T09:45:00", end: "2026-11-18T11:15:00" });
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.updateEvent"))[1]![3]).toMatchObject({ start: "2026-11-18T10:00:00", end: "2026-11-18T11:00:00" });
});

test("the shortest is 15 minutes and a move stops at the end of the day", async ({ page }) => {
  await setup(page, "Work week");
  const ev = timed(page, "Team meeting");
  await ev.focus();
  for (let i = 0; i < 6; i++) await page.keyboard.press("Shift+Alt+ArrowUp");
  await expect(status(page)).toHaveText(/Team meeting, Wednesday 10:00.* to 10:15/);
  await expect.poll(() => argsOf(page, "calendar.updateEvent"), { timeout: 4000 }).toHaveLength(1);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![3]).toMatchObject({ start: "2026-11-18T10:00:00", end: "2026-11-18T10:15:00" });
});

test("Escape puts the event back and writes nothing; leaving the event saves at once", async ({ page }) => {
  await setup(page, "Work week");
  const ev = timed(page, "Team meeting");
  const top = (await ev.boundingBox())!.y;
  await ev.focus();
  await page.keyboard.press("Alt+ArrowDown");
  await expect(page.locator("[data-key-hint]")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-key-hint]")).toHaveCount(0);
  await expect(status(page)).toHaveText(/Team meeting, put back/);
  expect(Math.round((await ev.boundingBox())!.y - top)).toBe(0);
  await page.waitForTimeout(1300);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  // Back to where it began by keys: nothing to save.
  await page.keyboard.press("Alt+ArrowDown");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(status(page)).toHaveText(/back where it was/);
  await page.waitForTimeout(1300);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  // Focus leaving the event saves.
  await page.keyboard.press("Alt+ArrowDown");
  await page.getByRole("button", { name: "Day", exact: true }).focus();
  await expect.poll(() => argsOf(page, "calendar.moveEvent"), { timeout: 800 }).toHaveLength(1);
});

test("an event of a read-only calendar does not move and says why", async ({ page }) => {
  await setup(page, "Work week");
  await timed(page, "Client visit").focus();
  await page.keyboard.press("Alt+ArrowDown");
  await expect(status(page)).toHaveText(/Can't move: Shared is read-only/);
  await expect(page.locator("[data-key-hint]")).toHaveCount(0);
  await page.waitForTimeout(1300);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
});

test("a meeting the user organises asks once, after the pause, not at each key", async ({ page }) => {
  await setup(page, "Work week", { meeting: true });
  await timed(page, "Team meeting").focus();
  await page.keyboard.press("Alt+ArrowDown");
  await page.keyboard.press("Alt+ArrowDown");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible({ timeout: 4000 });
  await expect(dialog).toContainText("Send the update?");
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  await dialog.getByRole("button", { name: "Don't send" }).click();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([21, null, 1800, false]);
});

test("a recurring event moves only that occurrence, with the toast that says so", async ({ page }) => {
  await setup(page, "Work week");
  await timed(page, "Stand-up").focus();
  await page.keyboard.press("Alt+ArrowDown");
  await expect.poll(() => argsOf(page, "calendar.moveEvent"), { timeout: 4000 }).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([23, "2026-11-19T09:00:00", 900, false]);
  await expect(page.getByRole("status").filter({ hasText: "Moved this “Stand-up” only" })).toBeVisible();
});

test("the arrow keys move the focus between events and change nothing", async ({ page }) => {
  await setup(page, "Work week");
  await timed(page, "Client visit").focus();
  await page.keyboard.press("ArrowRight");
  await expect(timed(page, "Team meeting")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(timed(page, "Stand-up")).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(timed(page, "Team meeting")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(timed(page, "Team meeting")).toBeFocused();
  // Arrow keys only move the focus: nothing is selected, moved or opened.
  await expect(page.locator(".popover")).toHaveCount(0);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
});

test("the focus follows a moved event to its new place", async ({ page }) => {
  await setup(page, "Work week");
  await timed(page, "Team meeting").focus();
  await page.keyboard.press(await dayKey(page, "ArrowRight"));
  await expect.poll(() => argsOf(page, "calendar.moveEvent"), { timeout: 4000 }).toHaveLength(1);
  await expect(page.getByRole("status").filter({ hasText: /Moved “Team meeting” to/ })).toBeVisible();
  await expect(timed(page, "Team meeting")).toBeFocused();
});

test("the grid takes a cursor over free time: arrows move it, Shift extends it, Enter opens the title, Escape drops the block", async ({ page }) => {
  await setup(page, "Work week");
  const grid = page.locator(".scroll");
  await grid.focus();
  await expect(page.locator("[data-slot]")).toHaveCount(0);
  await page.keyboard.press("ArrowDown");
  const cursor = page.locator("[data-slot]");
  await expect(cursor).toBeVisible();
  await expect(status(page)).toHaveText(/Wed.*18.*08:30.* to 09:00.*, empty/);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(status(page)).toHaveText(/Thu.*19.*08:30.* to 09:15.*, empty/);
  await page.keyboard.press("Enter");
  const title = page.getByRole("textbox", { name: "Event title" });
  await expect(title).toBeFocused();
  await expect(cursor).toHaveCount(0);
  await title.fill("Planning");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({ title: "Planning", start: "2026-11-19T08:30:00", end: "2026-11-19T09:15:00", allDay: false });
  await expect(grid).toBeFocused();
  // A character starts the title with it; Escape drops the block and gives the focus back.
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("h");
  await expect(title).toHaveValue("h");
  await page.keyboard.type("i");
  await expect(title).toHaveValue("hi");
  await page.keyboard.press("Escape");
  await expect(title).toHaveCount(0);
  await expect(grid).toBeFocused();
  expect(await argsOf(page, "calendar.createEvent")).toHaveLength(1);
});

test("Month: Option+Down moves a week and the day key a day, saved once, with Undo", async ({ page }) => {
  await setup(page, "Month");
  const ev = page.locator(".month .event:not(.landing)", { hasText: "Team meeting" });
  await ev.focus();
  await page.keyboard.press("Alt+ArrowDown");
  await page.keyboard.press(await dayKey(page, "ArrowRight"));
  await expect(page.locator(".month .event.landing")).toBeVisible();
  await expect(page.locator("[data-key-hint]")).toContainText("Moving “Team meeting”");
  await expect(status(page)).toHaveText(/Team meeting, Thursday.*26.*10:00/);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  await expect.poll(() => argsOf(page, "calendar.moveEvent"), { timeout: 4000 }).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([21, null, 8 * 86_400, false]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.moveEvent"))[1]![2]).toBe(-8 * 86_400);
});

test("Month: Escape puts the event back; the arrow keys walk between events", async ({ page }) => {
  await setup(page, "Month");
  const chip = (text: string) => page.locator(".month .event:not(.landing)", { hasText: text });
  await chip("Team meeting").focus();
  await page.keyboard.press("Alt+ArrowUp");
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-key-hint]")).toHaveCount(0);
  await page.waitForTimeout(1300);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  await page.keyboard.press("ArrowRight");
  await expect(chip("Stand-up")).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(chip("Team meeting")).toBeFocused();
});

test("All-day row: the day key moves the bar, Shift+Option+Right lengthens it, saved once", async ({ page }) => {
  await setup(page, "Work week");
  const bar = page.locator(".allday-event", { hasText: "Off site" });
  await bar.focus();
  await page.keyboard.press(await dayKey(page, "ArrowRight"));
  await expect(status(page)).toHaveText(/Off site, Wed 18 – Thu.*19/);
  await page.keyboard.press("Shift+Alt+ArrowRight");
  await expect(page.locator("[data-key-hint]")).toBeVisible();
  expect(await calls(page)).not.toContain("calendar.updateEvent");
  await expect.poll(() => argsOf(page, "calendar.updateEvent"), { timeout: 4000 }).toHaveLength(1);
  expect(await argsOf(page, "calendar.moveEvent")).toHaveLength(0);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![3]).toMatchObject({ start: "2026-11-18T00:00:00", end: "2026-11-21T00:00:00", allDay: true });
});
