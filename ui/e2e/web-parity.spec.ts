/**
 * The web client's parity flows (card p4-new-02): scheduling, free/busy and
 * in-page reminders. They run the UI against the stub bridge with the
 * properties the web bridge reports (no composer window, in-page
 * reminders), so they check the UI's use of the bridge; the bridge itself
 * and the core are covered by Rust and Node tests, and a real browser
 * session is listed as unverified in docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

interface Recorded {
  method: string;
  args: unknown[];
}

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** What the web bridge reports, on top of the stub's synthetic data. */
async function asWeb(page: Page) {
  await page.addInitScript(() => {
    window.__nomailerStubProps = {
      hasComposerWindow: false,
      "calendar.scheduling": true,
      "calendar.reminders.inPage": true,
    };
  });
}

test("a due reminder opens the panel, which says its limits, and Dismiss closes it", async ({ page }) => {
  await asWeb(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__due = true;
    const start = Date.now() + 5 * 60_000;
    w.__nomailerStubOverrides = {
      "calendar.reminders.list": () =>
        w.__due
          ? [
              {
                accountId: 1,
                eventId: 21,
                recurrenceId: null,
                alert: "1",
                fireAt: Date.now() - 1000,
                start,
                end: start + 3_600_000,
                allDay: false,
                title: "Team meeting",
                location: "Room 1",
                calendar: "Calendar",
              },
            ]
          : [],
      "calendar.reminders.dismiss": () => {
        w.__due = false;
      },
    };
  });
  await page.goto("/");
  const panel = page.getByRole("dialog", { name: "Reminders" });
  await expect(panel).toBeVisible();
  await expect(panel.getByText("1 Reminder", { exact: true })).toBeVisible();
  await expect(panel.getByText("Team meeting")).toBeVisible();
  await expect(panel.getByText(/only while NoMailer is open/)).toBeVisible();
  await expect(page).toHaveTitle(/^\(1\) /);
  await panel.getByRole("button", { name: "Dismiss", exact: true }).click();
  await expect(panel).toBeHidden();
  await expect.poll(() => calls(page)).toContain("calendar.reminders.dismiss");
  // The web bridge tells the page that the list changed; the stub does not.
  await page.evaluate(() => window.__nomailerStub?.emit("calendar.reminders.onChanged"));
  await expect(page).not.toHaveTitle(/^\(/);
});

test("browser notifications stay off until the user turns them on", async ({ page }) => {
  await asWeb(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    const asked: string[] = [];
    w.__asked = asked;
    class FakeNotification {
      static permission: NotificationPermission = "default";
      static async requestPermission() {
        asked.push("asked");
        FakeNotification.permission = "granted";
        return "granted" as const;
      }
    }
    w.Notification = FakeNotification;
    w.__nomailerStubOverrides = {
      "calendar.reminders.list": () => [
        {
          accountId: 1,
          eventId: 21,
          recurrenceId: null,
          alert: "1",
          fireAt: Date.now(),
          start: Date.now() + 60_000,
          end: Date.now() + 3_600_000,
          allDay: false,
          title: "Standup",
          location: null,
          calendar: "Calendar",
        },
      ],
    };
  });
  await page.goto("/");
  const panel = page.getByRole("dialog", { name: "Reminders" });
  await expect(panel).toBeVisible();
  const toggle = panel.getByRole("switch", { name: /Browser notifications/ });
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  expect(await page.evaluate(() => (window as unknown as { __asked: string[] }).__asked)).toEqual([]);
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  expect(await page.evaluate(() => localStorage.getItem("reminderNotifications"))).toBe("1");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  expect(await page.evaluate(() => localStorage.getItem("reminderNotifications"))).toBeNull();
});

test("a meeting with an attendee is sent, and its free/busy is looked up", async ({ page }) => {
  await asWeb(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      "calendar.lookupAvailability": (_a: unknown, addresses: string[]) =>
        addresses.map((email) => ({ email, available: false, busy: [] })),
    };
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /New event/ }).first().click();
  await page.getByRole("textbox", { name: /Title/ }).first().fill("Planning");
  const attendees = page.locator("#event-attendees");
  await attendees.fill("guest@example.test");
  await attendees.press("Enter");
  await expect.poll(() => calls(page)).toContain("calendar.lookupAvailability");
  await expect(page.getByText(/Free\/busy not available/).first()).toBeVisible();
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create?.[3]).toBe(true);
  expect((create?.[2] as { attendees: { email: string }[] }).attendees[0]?.email).toBe("guest@example.test");
});

test("an invitation is answered with a reply and a new time is proposed", async ({ page }) => {
  await asWeb(page);
  await page.addInitScript(() => {
    // On a five-minute mark, which the proposal's time fields require.
    const start = Math.ceil((Date.now() + 2 * 86_400_000) / 300_000) * 300_000;
    window.__nomailerStubOverrides = {
      "calendar.loadInvitation": () => ({
        method: "REQUEST",
        title: "Design review",
        start,
        end: start + 3_600_000,
        allDay: false,
        recurring: false,
        location: "Meeting room 2",
        organizer: "organizer@example.test",
        attendees: 3,
        canRespond: true,
        eventId: null,
        myStatus: "needs-action",
      }),
      "calendar.respondInvitation": () => ({ replyQueued: true }),
    };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  const card = page.getByRole("region", { name: "Meeting invitation" });
  await expect(card).toBeVisible();
  await expect(card.getByText("Design review")).toBeVisible();
  await card.getByRole("button", { name: "Tentative" }).click();
  await expect(card.getByText(/answer was sent to the organiser/)).toBeVisible();
  const [respond] = await argsOf(page, "calendar.respondInvitation");
  expect(respond?.[1]).toBe("tentative");
  await card.getByRole("button", { name: "Propose new time" }).click();
  await card.getByRole("button", { name: "Send proposal" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.proposeTime");
  await expect(card.getByText(/proposal of a new time was sent/)).toBeVisible();
});
