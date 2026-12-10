/**
 * Card ux-114, slice 1: direct manipulation in the time grid ("Moving,
 * copying, resizing and creating by dragging" in docs/02-architecture.md):
 * drag on empty time to create with the title typed in place, resize by the
 * top and bottom edges, move with a ghost and a live label, Option-drag to
 * copy, the read-only feedback, "Send the update?" with the old and new time,
 * and Undo with the toast and the key. The week is Mon 16 to Fri 20
 * November 2026 (the pinned clock is Wed 18), 48 px an hour.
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

/** Wed 18 Nov: "Team meeting" 10:00 to 11:00 in Calendar; Tue 17 Nov: "Client visit" 14:00 to 15:00 in the read-only Shared. */
async function setup(page: Page, options: { meeting?: boolean } = {}) {
  await page.addInitScript((meeting) => {
    const at = (day: number, hour: number) => new Date(2026, 10, day, hour, 0, 0).getTime();
    const occ = (eventId: number, title: string, calendarId: number, day: number, from: number, to: number) => ({
      eventId,
      recurrenceId: null,
      start: at(day, from),
      end: at(day, to),
      allDay: false,
      title,
      location: null,
      calendarIds: [calendarId],
      recurring: false,
      myStatus: null,
      status: null,
      pending: false,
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
    const full = (eventId: number, title: string, calendarId: number, day: number, from: number, to: number) => ({
      eventId,
      recurrenceId: null,
      calendarIds: [calendarId],
      title,
      description: "Synthetic notes",
      location: null,
      start: `2026-11-${day}T${String(from).padStart(2, "0")}:00:00`,
      end: `2026-11-${day}T${String(to).padStart(2, "0")}:00:00`,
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
      ...(meeting && eventId === 21
        ? { canNotify: true, isOrganizer: true, attendees: [{ email: "lan@example.test", name: "Lan", status: "needs-action" }] }
        : {}),
    });
    // The stub does not keep a change, so the events remember their times as the core would.
    const times: Record<number, { start: string; end: string }> = {};
    window.__nomailerStubOverrides = {
      "calendar.updateEvent": (id: unknown, _r: unknown, _s: unknown, fields: { start: string; end: string }) => {
        times[Number(id)] = { start: fields.start, end: fields.end };
      },
      "calendar.listCalendars": [cal(1, "Calendar", true, true), cal(2, "Shared", false, false)],
      "calendar.listOccurrences": [occ(21, "Team meeting", 1, 18, 10, 11), occ(22, "Client visit", 2, 17, 14, 15)],
      "calendar.loadEvent": (id: unknown) => ({
        ...(id === 22 ? full(22, "Client visit", 2, 17, 14, 15) : full(21, "Team meeting", 1, 18, 10, 11)),
        ...times[Number(id)],
      }),
      "calendar.createEvent": 99,
    };
  }, options.meeting ?? false);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: "Work week", exact: true }).click();
  await expect(page.locator(".event.timed", { hasText: "Team meeting" })).toBeVisible();
}

/** Client coordinates of a day column (0 is Monday) and an hour of the day, to the middle of the column. */
async function at(page: Page, column: number, hour: number, dx = 0) {
  const box = (await page.locator(".columns").boundingBox())!;
  const w = box.width / 5;
  return { x: box.x + w * column + w / 2 + dx, y: box.y + hour * HOUR };
}

async function drag(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 1, from.y + 6, { steps: 2 });
  await page.mouse.move(to.x, to.y, { steps: 8 });
}

const copyModifier = (page: Page) => page.evaluate(() => (/Mac/.test(navigator.platform) ? "Alt" : "Control"));

test("dragging on empty time makes a block with a live label, the title is typed in it and Enter saves", async ({ page }) => {
  await setup(page);
  await drag(page, await at(page, 3, 10), await at(page, 3, 11.5));
  const tip = page.locator(".drag-tip");
  await expect(tip).toContainText("1 h 30 min");
  await expect(page.locator(".mark")).toHaveCount(2);
  await expect(page.locator("[data-new-block]")).toBeVisible();
  await page.mouse.up();
  const title = page.getByRole("textbox", { name: "Event title" });
  await expect(title).toBeFocused();
  await expect(page.locator(".strip").getByRole("button", { name: "More options" })).toBeVisible();
  expect(await calls(page)).not.toContain("calendar.createEvent");
  await title.fill("Call Harbor about invoices");
  await page.keyboard.press("Enter");
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create![0]).toBe(1);
  expect(create![1]).toBe(1);
  expect(create![2]).toMatchObject({ title: "Call Harbor about invoices", start: "2026-11-19T10:00:00", end: "2026-11-19T11:30:00", allDay: false });
  await expect(page.getByRole("status").filter({ hasText: "Event created" })).toBeVisible();
});

test("Enter on an empty title does nothing, Escape and a click elsewhere drop the block, a click elsewhere saves a typed title", async ({ page }) => {
  await setup(page);
  await drag(page, await at(page, 3, 10), await at(page, 3, 11));
  await page.mouse.up();
  const title = page.getByRole("textbox", { name: "Event title" });
  await page.keyboard.press("Enter");
  await expect(title).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(title).toHaveCount(0);
  await drag(page, await at(page, 3, 10), await at(page, 3, 11));
  await page.mouse.up();
  const away = await at(page, 0, 16);
  await page.mouse.click(away.x, away.y);
  await expect(title).toHaveCount(0);
  expect(await calls(page)).not.toContain("calendar.createEvent");
  await drag(page, await at(page, 3, 10), await at(page, 3, 11));
  await page.mouse.up();
  await title.fill("Typed then clicked away");
  await page.mouse.click(away.x, away.y);
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
});

test("a single click on empty time creates nothing (it selects, card ux-117); dragging upward makes the pressed time the end; the shortest is 15 minutes", async ({ page }) => {
  await setup(page);
  const p = await at(page, 3, 10);
  await page.mouse.click(p.x, p.y);
  await expect(page.locator("[data-new-block]")).toHaveCount(0);
  await drag(page, await at(page, 3, 11.5), await at(page, 3, 10));
  await expect(page.locator(".drag-tip")).toContainText("1 h 30 min");
  await page.mouse.up();
  await page.getByRole("textbox", { name: "Event title" }).fill("Upward");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.createEvent"))[0]![2]).toMatchObject({ start: "2026-11-19T10:00:00", end: "2026-11-19T11:30:00" });
  await drag(page, await at(page, 4, 14), await at(page, 4, 14.02));
  await page.mouse.up();
  await page.getByRole("textbox", { name: "Event title" }).fill("Short");
  await page.keyboard.press("Enter");
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.createEvent"))[1]![2]).toMatchObject({ start: "2026-11-20T14:00:00", end: "2026-11-20T14:15:00" });
});

test("More options opens the editor with the title, time and calendar chosen; nothing is saved", async ({ page }) => {
  await setup(page);
  await drag(page, await at(page, 3, 9), await at(page, 3, 10));
  await page.mouse.up();
  await page.getByRole("textbox", { name: "Event title" }).fill("Plan the move");
  await page.locator(".strip").getByRole("combobox", { name: "Calendar" }).selectOption({ label: "Calendar" });
  await page.locator(".strip").getByRole("button", { name: "More options" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByLabel("Title")).toHaveValue("Plan the move");
  expect(await calls(page)).not.toContain("calendar.createEvent");
});

test("the strip offers only calendars that can be written to", async ({ page }) => {
  await setup(page);
  await drag(page, await at(page, 3, 9), await at(page, 3, 10));
  await page.mouse.up();
  const options = await page.locator(".strip select option").allTextContents();
  expect(options).toEqual(["Calendar"]);
});

test("Escape while dragging to create, and releasing outside the grid, write nothing", async ({ page }) => {
  await setup(page);
  await drag(page, await at(page, 3, 10), await at(page, 3, 11));
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator("[data-new-block]")).toHaveCount(0);
  await drag(page, await at(page, 3, 10), await at(page, 3, 11));
  await page.mouse.move(5, 5);
  await expect(page.locator(".drag-tip")).toContainText("Release to cancel");
  await page.mouse.up();
  await expect(page.locator("[data-new-block]")).toHaveCount(0);
  expect(await calls(page)).not.toContain("calendar.createEvent");
});

test("the bottom edge changes the end in 15-minute steps with a live label; Undo puts it back", async ({ page }) => {
  await setup(page);
  const ev = page.locator(".event.timed", { hasText: "Team meeting" });
  await ev.hover();
  const box = (await ev.boundingBox())!;
  const grab = { x: box.x + box.width / 2, y: box.y + box.height - 3 };
  await page.mouse.move(grab.x, grab.y);
  await page.mouse.down();
  await page.mouse.move(grab.x, grab.y + 10, { steps: 3 });
  await page.mouse.move(grab.x, grab.y + 36, { steps: 6 });
  await expect(page.locator(".drag-tip")).toContainText("(was 1 h)");
  await expect(page.locator(".endline")).toBeVisible();
  await expect(page.locator(".mark")).toHaveCount(2);
  await page.mouse.up();
  await expect.poll(() => calls(page)).toContain("calendar.updateEvent");
  const [update] = await argsOf(page, "calendar.updateEvent");
  expect(update![0]).toBe(21);
  expect(update![2]).toBe("series");
  expect(update![3]).toMatchObject({ start: "2026-11-18T10:00:00", end: "2026-11-18T11:45:00" });
  await expect(page.getByRole("status").filter({ hasText: /Changed “Team meeting” to/ })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.updateEvent"))[1]![3]).toMatchObject({ end: "2026-11-18T11:00:00" });
});

test("the top edge changes the start and keeps the end", async ({ page }) => {
  await setup(page);
  const ev = page.locator(".event.timed", { hasText: "Team meeting" });
  const box = (await ev.boundingBox())!;
  const grab = { x: box.x + box.width / 2, y: box.y + 2 };
  await page.mouse.move(grab.x, grab.y);
  await page.mouse.down();
  await page.mouse.move(grab.x, grab.y - 8, { steps: 3 });
  await page.mouse.move(grab.x, grab.y - 24, { steps: 5 });
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![3]).toMatchObject({ start: "2026-11-18T09:30:00", end: "2026-11-18T11:00:00" });
});

test("dragging the top edge past the end stops 15 minutes short of it", async ({ page }) => {
  await setup(page);
  const box = (await page.locator(".event.timed", { hasText: "Team meeting" }).boundingBox())!;
  const x = box.x + box.width / 2;
  await page.mouse.move(x, box.y + 2);
  await page.mouse.down();
  await page.mouse.move(x, box.y + 10, { steps: 3 });
  await page.mouse.move(x, box.y + 300, { steps: 8 });
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![3]).toMatchObject({ start: "2026-11-18T10:45:00", end: "2026-11-18T11:00:00" });
});

test("a move shows the ghost at the old place and the label; releasing moves it once; Cmd/Ctrl+Z moves it back", async ({ page }) => {
  await setup(page);
  const ev = page.locator(".event.timed", { hasText: "Team meeting" });
  const box = (await ev.boundingBox())!;
  const from = { x: box.x + box.width / 2, y: box.y + 20 };
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 5, from.y + 5, { steps: 2 });
  await page.mouse.move(from.x + box.width, from.y + 24, { steps: 8 });
  await expect(page.locator(".ghost")).toBeVisible();
  await expect(page.locator(".drag-tip")).toContainText("1 day later, 30 min later");
  await expect(page.locator(".mark")).toHaveCount(2);
  await page.mouse.up();
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.moveEvent"))[0]).toEqual([21, null, 86_400 + 1800, false]);
  await expect(page.getByRole("status").filter({ hasText: /Moved “Team meeting” to/ })).toBeVisible();
  await page.keyboard.press("ControlOrMeta+z");
  await expect.poll(() => argsOf(page, "calendar.moveEvent")).toHaveLength(2);
  expect((await argsOf(page, "calendar.moveEvent"))[1]![2]).toBe(-(86_400 + 1800));
});

test("Escape during a move puts the event back and writes nothing", async ({ page }) => {
  await setup(page);
  const box = (await page.locator(".event.timed", { hasText: "Team meeting" }).boundingBox())!;
  await page.mouse.move(box.x + 20, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 30, box.y + 80, { steps: 5 });
  await expect(page.locator(".ghost")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".ghost")).toHaveCount(0);
  expect(await calls(page)).not.toContain("calendar.moveEvent");
});

test("a click still selects an event and a double-click on empty time still opens the editor", async ({ page }) => {
  await setup(page);
  await page.locator(".event.timed", { hasText: "Team meeting" }).click();
  await expect(page.locator(".popover")).toBeVisible();
  await page.keyboard.press("Escape");
  const p = await at(page, 3, 15);
  await page.mouse.dblclick(p.x, p.y);
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("Option-drag (Ctrl outside macOS) copies: the original stays, a new event is created, Undo deletes it", async ({ page }) => {
  await setup(page);
  const key = await copyModifier(page);
  const box = (await page.locator(".event.timed", { hasText: "Team meeting" }).boundingBox())!;
  await page.keyboard.down(key);
  await page.mouse.move(box.x + 20, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 30, box.y + 26, { steps: 2 });
  await page.mouse.move(box.x + box.width + 20, box.y + 68, { steps: 8 });
  await expect(page.locator(".copy-clone")).toBeVisible();
  await expect(page.locator(".drag-tip")).toContainText("Copy ·");
  await page.mouse.up();
  await page.keyboard.up(key);
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create![2]).toMatchObject({ title: "Team meeting", start: "2026-11-19T11:00:00", end: "2026-11-19T12:00:00", repeat: null, allDay: false });
  expect(create![2]).not.toHaveProperty("attendees");
  await expect(page.getByRole("status").filter({ hasText: /Copied “Team meeting” to/ })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => argsOf(page, "calendar.deleteEvent")).toEqual([[99, null, "series", false]]);
});

test("a read-only calendar's event cannot be moved or resized, says why, and can be copied out", async ({ page }) => {
  await setup(page);
  const ev = page.locator(".event.timed", { hasText: "Client visit" });
  await expect(ev.locator(".edge")).toHaveCount(0);
  const box = (await ev.boundingBox())!;
  await page.mouse.move(box.x + 20, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 30, box.y + 40, { steps: 3 });
  await page.mouse.move(box.x + box.width + 30, box.y + 90, { steps: 6 });
  await expect(page.locator(".drag-tip")).toContainText("Can't move: Shared is read-only.");
  await expect(page.locator(".drag-tip")).toContainText("makes a copy in your calendar");
  await page.mouse.up();
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  expect(await calls(page)).not.toContain("calendar.createEvent");
  const key = await copyModifier(page);
  await page.keyboard.down(key);
  await page.mouse.move(box.x + 20, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 30, box.y + 40, { steps: 3 });
  await page.mouse.move(box.x + box.width + 30, box.y + 90, { steps: 6 });
  await page.mouse.up();
  await page.keyboard.up(key);
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  // It goes to the calendar new events start in, not the read-only one.
  expect((await argsOf(page, "calendar.createEvent"))[0]![1]).toBe(1);
});

test("a meeting the user organises asks Send the update? with the new and old time; Cancel writes nothing", async ({ page }) => {
  await setup(page, { meeting: true });
  const box = (await page.locator(".event.timed", { hasText: "Team meeting" }).boundingBox())!;
  await page.mouse.move(box.x + 20, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 24, box.y + 30, { steps: 2 });
  await page.mouse.move(box.x + 24, box.y + 20 + 48, { steps: 6 });
  await page.mouse.up();
  const dialog = page.getByRole("dialog", { name: "Send the update?" });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator(".was")).toContainText("New");
  await expect(dialog.locator(".was")).toContainText("11:00");
  await expect(dialog.locator(".was s")).toContainText("10:00");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(await calls(page)).not.toContain("calendar.moveEvent");
  // Resizing the meeting asks too.
  const ev = page.locator(".event.timed", { hasText: "Team meeting" });
  const b = (await ev.boundingBox())!;
  await page.mouse.move(b.x + b.width / 2, b.y + b.height - 3);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height + 8, { steps: 3 });
  await page.mouse.move(b.x + b.width / 2, b.y + b.height + 24, { steps: 4 });
  await page.mouse.up();
  await expect(page.getByRole("dialog", { name: "Send the update?" })).toBeVisible();
  await page.getByRole("button", { name: "Send update" }).click();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(1);
  expect((await argsOf(page, "calendar.updateEvent"))[0]![5]).toBe(true);
});
