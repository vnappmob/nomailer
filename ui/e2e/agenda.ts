/**
 * The agenda the calendar-in-Mail tests share (cards ux-118, ux-128): a
 * calendar with synthetic events around the pinned clock, Wednesday
 * 18 November 2026, 12:00, and the window at `width` px.
 */
import { expect, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

export async function setup(page: Page, width: number) {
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
