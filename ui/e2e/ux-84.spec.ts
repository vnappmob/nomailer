/**
 * Card ux-84: the invitation card for an update, an older update and a
 * cancellation of a meeting already in the calendar ("Updates and
 * cancellations of a meeting in the calendar (card ux-84)" in
 * docs/02-architecture.md; approved screens `mail-invitation-update`,
 * `mail-invitation-update-applied`, `mail-invitation-update-old` and
 * `mail-invitation-cancelled`). The stub bridge answers with a synthetic
 * meeting on `example.test`; what the shell would store is kept in the page.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const SHOTS = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env
  .NOMAILER_UX84_SHOTS;

/** Saves a screenshot in light and dark when `NOMAILER_UX84_SHOTS` names a directory (the card's review). */
async function shoot(page: Page, name: string) {
  if (!SHOTS) return;
  for (const theme of ["light", "dark"]) {
    await page.evaluate((t) => document.documentElement.setAttribute("data-theme", t), theme);
    await page.waitForTimeout(100);
    await page.screenshot({ path: `${SHOTS}/${name}-${theme}.png` });
  }
  await page.evaluate(() => document.documentElement.removeAttribute("data-theme"));
}

type Scenario = "update" | "older" | "cancel";

/**
 * The first message carries the meeting of `scenario`: an update moved by a
 * day into another room, the original invitation after that update was
 * applied, or the organizer's cancellation. `stored` is the answer the
 * calendar holds; the answers change it as the shell would.
 */
async function setup(page: Page, scenario: Scenario, opts: { stored?: string; changes?: string[] } = {}) {
  await pinClock(page);
  await page.addInitScript(
    ({ scenario, stored, changes }) => {
      window.__nomailerStubProps = { "calendar.scheduling": true };
      const day = 86_400_000;
      // Thursday and Friday of the pinned week, 14:00 and 15:00 local time.
      const base = new Date(2026, 10, 19, 14, 0).getTime();
      const thu = { start: base, end: base + 3_600_000 };
      const fri = { start: base + day + 3_600_000, end: base + day + 7_200_000 };
      const page = { status: stored, applied: false, inCalendar: true };
      (window as unknown as { __ux84: typeof page }).__ux84 = page;
      const older = scenario === "older";
      const message = older ? thu : fri;
      window.__nomailerStubOverrides = {
        "calendar.loadInvitation": () => ({
          method: scenario === "cancel" ? "CANCEL" : "REQUEST",
          title: "Design review",
          ...message,
          allDay: false,
          recurring: false,
          location: older ? "Meeting room 2, 4th floor" : "Meeting room 3, 5th floor",
          organizer: "organizer@example.test",
          attendees: 4,
          canRespond: scenario !== "cancel",
          eventId: page.inCalendar ? 41 : null,
          myStatus: page.status,
          freshness: !page.inCalendar ? null : scenario === "update" && !page.applied ? "newer" : older ? "older" : "same",
          changes: scenario === "update" && !page.applied ? changes : [],
          previous: page.inCalendar
            ? {
                ...(scenario === "update" && !page.applied ? thu : fri),
                allDay: false,
                recurring: false,
                location: scenario === "update" && !page.applied ? "Meeting room 2, 4th floor" : "Meeting room 3, 5th floor",
                title: "Design review",
                firstRecurrenceId: null,
              }
            : null,
          recurrenceId: null,
          sequence: older ? 1 : 2,
        }),
        "calendar.respondInvitation": (_id: unknown, response: unknown) => {
          if (response === "remove") {
            page.inCalendar = false;
            return { replyQueued: false };
          }
          const same = response === "update" || response === page.status;
          page.applied = true;
          if (response !== "update") page.status = String(response);
          return { replyQueued: !same };
        },
        "calendar.loadEvent": () => ({
          id: 41,
          title: "Design review",
          ...fri,
          allDay: false,
        }),
      };
    },
    { scenario, stored: opts.stored ?? "accepted", changes: opts.changes ?? ["when", "where"] },
  );
  await page.goto("/");
  await page.locator("button.row").first().click();
}

test("an update not in the calendar says so and lists what changed", async ({ page }) => {
  await setup(page, "update");
  const card = page.getByRole("region", { name: "Meeting update, not in your calendar yet" });
  await expect(card.getByRole("heading", { name: /Design review/ })).toContainText("Updated");
  await expect(card.getByText("Updated by organizer@example.test · not in your calendar yet")).toBeVisible();
  await expect(card.getByText(/^In your calendar/)).toHaveCount(0);
  await expect(card.getByText("What changed")).toBeVisible();
  const rows = card.locator("dl dd");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toHaveAttribute("aria-label", /^When: changed from Thu.* 19.* · .* to Fri.* 20.* · /);
  await expect(rows.nth(1)).toHaveAttribute(
    "aria-label",
    "Where: changed from Meeting room 2, 4th floor to Meeting room 3, 5th floor",
  );
  await expect(card.locator("dl del").nth(1)).toHaveText("Meeting room 2, 4th floor");
  await expect(card.getByRole("button", { name: "Update calendar" })).toBeVisible();
  // The answers stay; the current one is outlined and named in words.
  await expect(card.getByRole("button", { name: "Accept" })).toHaveAttribute("aria-pressed", "true");
  await expect(card.getByRole("button", { name: "Tentative" })).toHaveAttribute("aria-pressed", "false");
  await expect(card.getByRole("button", { name: "Propose new time" })).toBeVisible();
  await expect(card.getByRole("status")).toHaveText(
    "Your answer: Accepted. Update calendar keeps it and sends nothing to organizer@example.test. Choose another answer to change it; organizer@example.test is told.",
  );
  // Shown, not applied (invariant 7).
  expect(await calls(page)).not.toContain("calendar.respondInvitation");
  await shoot(page, "mail-invitation-update");

  await card.getByRole("button", { name: "Update calendar" }).click();
  const applied = page.getByRole("region", { name: "Meeting invitation" });
  await expect(applied.getByText("In your calendar · Accepted")).toBeVisible();
  await expect(applied.getByRole("status")).toHaveText(
    /^Calendar updated to this version at \d{1,2}:\d\d( [AP]M)?\. Nothing was sent to organizer@example\.test\.$/,
  );
  await expect(applied.getByText("What changed")).toHaveCount(0);
  await expect(applied.getByRole("button", { name: "Update calendar" })).toHaveCount(0);
  await expect(applied.getByRole("heading", { name: /Design review/ })).toContainText("Updated");
  expect(await argsOf(page, "calendar.respondInvitation")).toEqual([[expect.any(Number), "update"]]);
  await shoot(page, "mail-invitation-update-applied");

  // The line is for this view only.
  await page.locator("button.row").nth(1).click();
  await page.locator("button.row").first().click();
  await expect(page.getByText("In your calendar · Accepted")).toBeVisible();
  await expect(page.getByText(/Calendar updated to this version/)).toHaveCount(0);
});

test("choosing the answer the calendar holds applies the update and sends nothing", async ({ page }) => {
  await setup(page, "update");
  const card = page.getByRole("region", { name: "Meeting update, not in your calendar yet" });
  await card.getByRole("button", { name: "Accept" }).click();
  await expect(page.getByText(/^Calendar updated to this version at .*Nothing was sent/)).toBeVisible();
  expect(await argsOf(page, "calendar.respondInvitation")).toEqual([[expect.any(Number), "accepted"]]);
});

test("another answer is sent to the organizer as before", async ({ page }) => {
  await setup(page, "update");
  const card = page.getByRole("region", { name: "Meeting update, not in your calendar yet" });
  await card.getByRole("button", { name: "Tentative" }).click();
  const after = page.getByRole("region", { name: "Meeting invitation" });
  await expect(after.getByText("In your calendar · Tentatively accepted")).toBeVisible();
  await expect(after.getByRole("status")).toContainText("Your answer was sent to the organiser.");
  await expect(page.getByText(/Calendar updated to this version/)).toHaveCount(0);
});

test("an update without a visible change still waits for the user", async ({ page }) => {
  await setup(page, "update", { changes: [] });
  const card = page.getByRole("region", { name: "Meeting update, not in your calendar yet" });
  await expect(card.getByText("What changed")).toHaveCount(0);
  await expect(card.getByRole("status")).toContainText("organizer@example.test sent an update with no visible changes.");
  await expect(card.getByRole("button", { name: "Update calendar" })).toBeVisible();
  expect(await calls(page)).not.toContain("calendar.respondInvitation");
});

test("an update older than the calendar offers no answers, only the calendar", async ({ page }) => {
  await setup(page, "older");
  const card = page.getByRole("region", { name: "Meeting invitation" });
  await expect(card.getByText("This update is older than the one in your calendar")).toBeVisible();
  for (const name of ["Accept", "Tentative", "Decline", "Propose new time", "Update calendar"]) {
    await expect(card.getByRole("button", { name })).toHaveCount(0);
  }
  await expect(card.getByText(/^Your calendar has a later version: Fri.* 20.* · .*, Meeting room 3, 5th floor\. You answered Accepted\.$/)).toBeVisible();
  await shoot(page, "mail-invitation-update-old");
  await card.getByRole("button", { name: "Open in Calendar" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.loadEvent");
  expect(await argsOf(page, "calendar.loadEvent")).toEqual([[41, null]]);
});

test("a cancellation of a meeting in the calendar removes it on request, sending nothing", async ({ page }) => {
  await setup(page, "cancel");
  const card = page.getByRole("region", { name: "Meeting cancellation" });
  await expect(card.getByRole("heading", { name: /Design review/ })).toContainText("Cancelled");
  await expect(card.getByText("Cancelled by organizer@example.test · still in your calendar")).toBeVisible();
  await expect(card.locator(".line.gone")).toHaveCSS("text-decoration-line", "line-through");
  await expect(
    card.getByText("Removing it sends nothing to organizer@example.test. The meeting stays in your calendar until you remove it."),
  ).toBeVisible();
  expect(await calls(page)).not.toContain("calendar.respondInvitation");
  await shoot(page, "mail-invitation-cancelled");
  await card.getByRole("button", { name: "Remove from calendar" }).click();
  await expect(card.getByText("Not in your calendar")).toBeVisible();
  await expect(card.getByRole("button", { name: "Remove from calendar" })).toHaveCount(0);
  expect(await argsOf(page, "calendar.respondInvitation")).toEqual([[expect.any(Number), "remove"]]);
});
