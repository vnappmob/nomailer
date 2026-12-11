/**
 * Card ux-118: the calendar inside Mail. The rail's Calendar button opens a
 * peek after a 500 ms rest (and at once by Shift+F10 or a right-click); the
 * My Day pane docks beside the reading pane at 1440 px and opens over it at
 * 1280 and 900 px. The pinned clock is Wednesday 18 November 2026, 12:00.
 * Synthetic events only.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

async function setup(page: Page, width: number) {
  await pinClock(page);
  await page.setViewportSize({ width, height: 860 });
  await page.addInitScript(() => {
    const at = (day: number, hour: number, minute = 0) => new Date(2026, 10, day, hour, minute, 0).getTime();
    let id = 100;
    const occ = (title: string, day: number, from: [number, number], to: [number, number], location: string | null = null) => ({
      eventId: id++,
      recurrenceId: null,
      start: at(day, ...from),
      end: at(day, ...to),
      allDay: false,
      title,
      location,
      calendarIds: [1],
      recurring: false,
      myStatus: null,
      status: null,
      pending: false,
    });
    const list = [
      occ("Early stand-up", 18, [8, 0], [8, 15]),
      occ("Team stand-up", 18, [9, 0], [9, 15]),
      occ("Vendor review prep", 18, [11, 30], [12, 30], "Room 3"),
      occ("Dentist", 18, [15, 0], [16, 0], "Smile Clinic"),
      occ("Pilot users call", 18, [16, 30], [17, 0], "https://meet.example.test/pilot"),
      occ("Design review", 19, [14, 0], [15, 0], "Meeting room 2"),
      occ("Inventory check-in", 20, [11, 30], [12, 0]),
      occ("Pick up parcel", 20, [15, 30], [16, 0]),
    ];
    const local = (t: number) => {
      const d = new Date(t);
      const p = (n: number) => String(n).padStart(2, "0");
      return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}:00`;
    };
    window.__nomailerStubOverrides = {
      "calendar.loadEvent": (eventId: number) => {
        const o = list.find((x) => x.eventId === eventId) ?? list[0];
        return {
          eventId: o.eventId,
          recurrenceId: null,
          calendarIds: [1],
          title: o.title,
          description: null,
          location: o.location,
          start: local(o.start),
          end: local(o.end),
          timeZone: null,
          allDay: false,
          recurring: false,
          repeat: null,
          repeatCustom: false,
          reminderMinutes: null,
          participants: [],
          organizer: null,
          myStatus: null,
          mayWrite: true,
          mayDelete: true,
        };
      },
      "calendar.listCalendars": [
        { id: 1, name: "Calendar", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false, canSchedule: true },
      ],
      "calendar.listOccurrences": list,
    };
  });
  await page.goto("/");
  await expect(page.locator("#pane-list")).toBeVisible();
}

const railCalendar = (page: Page) => page.locator('.rail [data-rail="calendar"]');
const peek = (page: Page) => page.getByRole("dialog", { name: "Calendar: today and the next days" });
const myDay = (page: Page) => page.locator("aside.myday");
const myDayButton = (page: Page) => page.locator('[data-command="myDay"]');
const width = (page: Page, sel: string) => page.locator(sel).evaluate((el) => el.getBoundingClientRect().width);

test.describe("peek at 1440 px", () => {
  test.beforeEach(async ({ page }) => setup(page, 1440));

  test("opens after the pointer rests 500 ms and closes 300 ms after it leaves", async ({ page }) => {
    await railCalendar(page).hover();
    await page.clock.runFor(300);
    await expect(peek(page)).toHaveCount(0);
    await page.clock.runFor(300);
    await expect(peek(page)).toBeVisible();
    // Today from the last finished event, the event in progress marked Now, tomorrow, then one line.
    await expect(peek(page).locator("[data-agenda-row]").first()).toHaveAccessibleName(/Team stand-up/);
    await expect(peek(page)).not.toContainText("Early stand-up");
    await expect(peek(page).getByRole("button", { name: /Vendor review prep, Room 3, now/ })).toBeVisible();
    await expect(peek(page)).toContainText("Tomorrow");
    await expect(peek(page).getByRole("button", { name: "Friday 20 Nov: 2 events" })).toBeVisible();
    expect(Math.round(await width(page, "[data-calendar-peek]"))).toBe(540);
    // The bottom edge sits on the button's.
    const [p, b] = await Promise.all([
      page.locator("[data-calendar-peek]").boundingBox(),
      railCalendar(page).boundingBox(),
    ]);
    expect(Math.abs(p!.y + p!.height - (b!.y + b!.height))).toBeLessThan(2);
    // The pointer moves onto the peek: it stays.
    await page.mouse.move(p!.x + 300, p!.y + 40);
    await page.clock.runFor(600);
    await expect(peek(page)).toBeVisible();
    await page.mouse.move(900, 300);
    await page.clock.runFor(200);
    await expect(peek(page)).toBeVisible();
    await page.clock.runFor(200);
    await expect(peek(page)).toHaveCount(0);
  });

  test("Shift+F10 opens it at once on the event in progress; arrows move; Escape returns to the button", async ({ page }) => {
    await railCalendar(page).focus();
    await page.keyboard.press("Shift+F10");
    await expect(peek(page)).toBeVisible();
    await expect(page.locator(":focus")).toHaveAccessibleName(/Vendor review prep/);
    await page.keyboard.press("ArrowDown");
    await expect(page.locator(":focus")).toHaveAccessibleName(/Dentist/);
    await page.keyboard.press("Escape");
    await expect(peek(page)).toHaveCount(0);
    await expect(railCalendar(page)).toBeFocused();
  });

  test("a right-click opens it; Enter on an event opens it in Calendar", async ({ page }) => {
    await railCalendar(page).click({ button: "right" });
    await expect(peek(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(peek(page)).toHaveCount(0);
    await expect(page.locator("#pane-list")).toHaveCount(0);
    await expect(page.getByRole("dialog", { name: "Vendor review prep" })).toBeVisible();
  });

  test("a click outside closes it; Open Calendar switches; never in the Calendar module", async ({ page }) => {
    await railCalendar(page).click({ button: "right" });
    await page.locator("#pane-reader").click({ position: { x: 200, y: 300 } });
    await expect(peek(page)).toHaveCount(0);
    await railCalendar(page).click({ button: "right" });
    await peek(page).getByRole("button", { name: "Open Calendar" }).click();
    await expect(page.locator("#pane-list")).toHaveCount(0);
    await railCalendar(page).hover();
    await page.clock.runFor(800);
    await expect(peek(page)).toHaveCount(0);
    await railCalendar(page).click({ button: "right" });
    await expect(peek(page)).toHaveCount(0);
  });
});

test.describe("My Day", () => {
  test("docks at 1440 px: the list gives way, the reading pane keeps 560 px; the choice is remembered", async ({ page }) => {
    await setup(page, 1440);
    await expect(myDay(page)).toHaveCount(0);
    await myDayButton(page).click();
    await expect(myDay(page)).toHaveAttribute("data-myday", "dock");
    await expect(myDayButton(page)).toHaveAttribute("aria-pressed", "true");
    expect(Math.round(await width(page, "aside.myday"))).toBe(264);
    expect(await width(page, "#pane-reader")).toBeGreaterThanOrEqual(560);
    expect(await width(page, "#pane-list")).toBeGreaterThanOrEqual(320);
    await expect(myDay(page).getByRole("button", { name: /Vendor review prep, Room 3, now/ })).toBeVisible();
    await expect(myDay(page).getByRole("button", { name: "Join" })).toBeVisible();
    await expect(myDay(page).getByRole("button", { name: "Tomorrow: 1 event, first at 14:00" })).toBeVisible();
    await page.reload();
    await expect(myDay(page)).toHaveAttribute("data-myday", "dock");
    await page.keyboard.press("ControlOrMeta+Shift+KeyY");
    await expect(myDay(page)).toHaveCount(0);
  });

  test("a click shows the event's popover, read-only, and Open in Calendar opens it there", async ({ page }) => {
    await setup(page, 1440);
    await myDayButton(page).click();
    await myDay(page).getByRole("button", { name: /Dentist/ }).click();
    const pop = page.getByRole("dialog", { name: "Dentist" });
    await expect(pop).toBeVisible();
    await expect(pop.getByRole("button", { name: "Delete" })).toHaveCount(0);
    await pop.getByRole("button", { name: "Open in Calendar" }).click();
    await expect(page.locator("#pane-list")).toHaveCount(0);
    await expect(page.getByRole("dialog", { name: "Dentist" })).toBeVisible();
  });

  test("opens over the reading pane at 1280 px without narrowing it; closing keeps the choice", async ({ page }) => {
    await setup(page, 1280);
    const before = await width(page, "#pane-reader");
    await myDayButton(page).click();
    await expect(myDay(page)).toHaveAttribute("data-myday", "overlay");
    expect(await width(page, "#pane-reader")).toBe(before);
    expect(Math.round(await width(page, "aside.myday"))).toBe(264);
    await page.keyboard.press("Escape");
    await expect(myDay(page)).toHaveCount(0);
    await myDayButton(page).click();
    await expect(myDay(page)).toBeVisible();
    await page.locator("#pane-list").click({ position: { x: 100, y: 20 } });
    await expect(myDay(page)).toHaveCount(0);
    // The choice stayed on: a wider window docks it.
    await page.setViewportSize({ width: 1440, height: 860 });
    await expect(myDay(page)).toHaveAttribute("data-myday", "dock");
  });

  test("turned on and the window narrowed, it opens over the content; widened, it docks again (card ux-121)", async ({ page }) => {
    await setup(page, 1440);
    await myDayButton(page).click();
    await expect(myDay(page)).toHaveAttribute("data-myday", "dock");
    await page.setViewportSize({ width: 1280, height: 860 });
    await expect(myDay(page)).toHaveAttribute("data-myday", "overlay");
    await expect(myDayButton(page)).toHaveAttribute("aria-pressed", "true");
    await page.setViewportSize({ width: 900, height: 860 });
    await expect(myDay(page)).toHaveAttribute("data-myday", "overlay");
    await page.setViewportSize({ width: 1440, height: 860 });
    await expect(myDay(page)).toHaveAttribute("data-myday", "dock");
    // Closed over the content, it stays closed while the window stays narrow, and docks again when wider.
    await page.setViewportSize({ width: 1280, height: 860 });
    await expect(myDay(page)).toHaveAttribute("data-myday", "overlay");
    await page.keyboard.press("Escape");
    await expect(myDay(page)).toHaveCount(0);
    await page.setViewportSize({ width: 1200, height: 860 });
    await expect(myDay(page)).toHaveCount(0);
    await page.setViewportSize({ width: 1440, height: 860 });
    await expect(myDay(page)).toHaveAttribute("data-myday", "dock");
    // Turned off while docked, a narrow window shows nothing.
    await myDayButton(page).click();
    await page.setViewportSize({ width: 1280, height: 860 });
    await expect(myDay(page)).toHaveCount(0);
  });

  test("at 900 px it opens over the content and the folder flyout never shows with it", async ({ page }) => {
    await setup(page, 900);
    await page.getByRole("button", { name: "Show folders" }).click();
    await expect(page.locator("#pane-folders")).toBeVisible();
    await myDayButton(page).click();
    await expect(myDay(page)).toHaveAttribute("data-myday", "overlay");
    await expect(page.locator("#pane-folders")).toBeHidden();
    await expect(myDayButton(page)).toBeVisible();
    await page.getByRole("button", { name: "Show folders" }).click();
    await expect(myDay(page)).toHaveCount(0);
  });

  test("the month's twisty is on the month name's row, before it, with the arrows at the end (card ux-125)", async ({ page }) => {
    await setup(page, 1440);
    await myDayButton(page).click();
    const head = myDay(page).locator(".mini .head");
    const hide = head.getByRole("button", { name: "Hide the month" });
    await expect(hide).toHaveAttribute("aria-expanded", "true");
    const box = (l: Locator) => l.evaluate((el) => el.getBoundingClientRect().toJSON() as DOMRect);
    const twisty = await box(hide);
    const title = await box(head.locator(".title"));
    const next = await box(head.getByRole("button", { name: "Next month" }));
    const prev = await box(head.getByRole("button", { name: "Previous month" }));
    // One row: the centres line up within a pixel; the order is twisty, name, previous, next.
    for (const b of [title, prev, next]) expect(Math.abs(b.y + b.height / 2 - (twisty.y + twisty.height / 2))).toBeLessThanOrEqual(1);
    expect(twisty.right).toBeLessThanOrEqual(title.left);
    expect(title.left).toBeLessThan(prev.left);
    expect(prev.left).toBeLessThan(next.left);
    // Closed, the month name stays beside the same chevron position.
    await hide.click();
    const show = myDay(page).getByRole("button", { name: "November 2026" });
    await expect(show).toHaveAttribute("aria-expanded", "false");
    await expect(myDay(page).locator(".mini")).toHaveCount(0);
    const chevronClosed = await box(show.locator(".icon"));
    await show.click();
    const chevronOpen = await box(myDay(page).getByRole("button", { name: "Hide the month" }).locator(".icon"));
    expect(Math.abs(chevronClosed.left - chevronOpen.left)).toBeLessThanOrEqual(1);
  });
});
