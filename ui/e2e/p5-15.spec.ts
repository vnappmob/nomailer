/**
 * Card p5-15, slice 4: meetings of a calendar whose server sends no
 * invitations ("CalDAV and CardDAV (card p5-15, D83)", "Scheduling", in
 * docs/02-architecture.md; approved screens `cal-event-edit-dav` and
 * `cal-invite-dav-noreply`). The stub bridge answers with synthetic
 * calendars and events on `example.test`.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** The default calendar, with the route its invitations take. */
async function withCalendar(page: Page, route: Record<string, unknown>) {
  await page.addInitScript((r) => {
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      "calendar.listCalendars": [
        {
          id: 1,
          name: "Family",
          isDefault: true,
          isVisible: true,
          mayWrite: true,
          mayDelete: true,
          color: null,
          colorPending: false,
          ...r,
        },
      ],
    };
  }, route);
}

async function newMeeting(page: Page) {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /New event/ }).first().click();
  await page.getByRole("textbox", { name: /Title/ }).first().fill("Synthetic review");
  await page.locator("#event-attendees").fill("ann@example.test, bo@example.test, ");
}

test("invitations sent through the paired mail account say where they come from", async ({ page }) => {
  await withCalendar(page, {
    canSchedule: true,
    sendsFrom: { email: "me@home.example.test", account: "Personal" },
    noMailFor: null,
  });
  await newMeeting(page);
  await expect(
    page.getByText(
      "Invitations are sent from me@home.example.test (Personal). 2 attendees get an invitation; sent when you're online.",
    ),
  ).toBeVisible();
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create?.[3]).toBe(true);
});

test("without a mail account for the organizer the editor only saves", async ({ page }) => {
  await withCalendar(page, {
    canSchedule: false,
    sendsFrom: null,
    noMailFor: "me@family.example.test",
  });
  await newMeeting(page);
  await expect(
    page.getByText("Invitations can't be sent from this calendar: no mail account for me@family.example.test."),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: /^Send/ })).toHaveCount(0);
  await page.getByRole("button", { name: /^Save/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create?.[3]).toBeFalsy();
});

/** A meeting someone else organizes, in the calendar. */
async function invited(page: Page, noReplyFor: string | null) {
  await page.addInitScript((none) => {
    let status = "needs-action";
    const event = () => ({
      eventId: 21,
      recurrenceId: null,
      calendarIds: [1],
      title: "Team meeting",
      description: null,
      location: "Room 1",
      start: "2027-03-12T10:00:00",
      end: "2027-03-12T11:00:00",
      timeZone: null,
      allDay: false,
      recurring: false,
      repeat: null,
      repeatCustom: false,
      reminderMinutes: 15,
      participants: [
        { name: null, email: "board@example.test", roles: ["owner"], status: "accepted" },
        { name: null, email: "me@family.example.test", roles: ["attendee"], status },
      ],
      organizer: "board@example.test",
      myStatus: status,
      mayWrite: true,
      mayDelete: true,
      attendees: [],
      isOrganizer: false,
      canNotify: false,
      canRespond: true,
      noReplyFor: none,
    });
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      "calendar.loadEvent": event,
      "calendar.respondEvent": (_id: unknown, response: string) => {
        status = response;
        return { replyQueued: none === null, noReplyFor: none };
      },
    };
  }, noReplyFor);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.locator(".event", { hasText: "Team meeting" }).first().click();
}

test("a meeting in the calendar is answered from its popover, saved only when no mail account can reply", async ({
  page,
}) => {
  await invited(page, "me@family.example.test");
  const popover = page.getByRole("dialog", { name: "Team meeting" });
  await expect(
    popover.getByText(
      "Your answer can't be sent: no mail account for me@family.example.test. It is saved in your calendar only.",
    ),
  ).toBeVisible();
  await popover.getByRole("button", { name: "Tentative" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.respondEvent");
  const [answer] = await argsOf(page, "calendar.respondEvent");
  expect(answer).toEqual([21, "tentative"]);
  await expect(popover.getByText("Your answer: Tentative")).toBeVisible();
  await expect(popover.getByRole("button", { name: "Tentative" })).toHaveAttribute("aria-pressed", "true");
});

test("a meeting whose answer can be sent shows no warning", async ({ page }) => {
  await invited(page, null);
  const popover = page.getByRole("dialog", { name: "Team meeting" });
  await expect(popover.getByRole("button", { name: "Accept" })).toBeVisible();
  await expect(popover.getByText(/can't be sent/)).toHaveCount(0);
  await popover.getByRole("button", { name: "Accept" }).click();
  await expect(popover.getByText("Your answer: Accepted")).toBeVisible();
});
