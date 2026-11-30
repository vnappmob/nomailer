/**
 * Card l-01 (D59): calendar subscriptions, accounts without mail. Such an
 * account has no rail icon and no place in the Mail module; its calendar is
 * listed under Subscriptions, read-only, with Refresh; Add calendar,
 * Subscribe from web… and Settings, Accounts, Add account, Calendar
 * subscription fetch an address before saving; its Settings row has Refresh
 * now, Change address… and Remove…, and no mail actions. All data is
 * synthetic.
 */
import { expect, test, type Page } from "@playwright/test";
import { openDetails, pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const ADDRESS = "webcal://cal.example.test/published/token/holidays.ics";

async function withSubscription(page: Page) {
  await page.addInitScript(() => {
    const day = new Date();
    day.setHours(0, 0, 0, 0);
    const at = (h: number) => day.getTime() + h * 3_600_000;
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true, colour: 1, mail: true, calendar: true, contacts: true },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2, mail: true, calendar: true, contacts: true },
        { id: 50, name: "Team Holidays", username: "", isDefault: false, colour: 3, mail: false, calendar: true, contacts: false, host: "cal.example.test" },
      ],
      "calendar.listCalendars": (accountId: unknown) =>
        accountId === 50
          ? [{ id: 70, name: "Team Holidays", isDefault: false, isVisible: true, mayWrite: false, mayDelete: false, color: null, colorPending: false, canSchedule: false }]
          : [{ id: Number(accountId), name: "Calendar", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false, canSchedule: true }],
      "calendar.listOccurrences": (accountId: unknown) =>
        accountId === 50
          ? [
              {
                eventId: 81,
                recurrenceId: null,
                start: at(13),
                end: at(14),
                allDay: false,
                title: "Synthetic holiday",
                location: null,
                calendarIds: [70],
                recurring: false,
                myStatus: null,
                status: null,
                pending: false,
              },
            ]
          : [],
      "calendar.loadEvent": () => ({
        eventId: 81,
        recurrenceId: null,
        calendarIds: [70],
        title: "Synthetic holiday",
        description: null,
        location: null,
        start: "2027-03-12T13:00:00",
        end: "2027-03-12T14:00:00",
        timeZone: null,
        allDay: false,
        recurring: false,
        repeat: null,
        repeatCustom: false,
        reminderMinutes: null,
        participants: [],
        organizer: null,
        myStatus: null,
        mayWrite: false,
        mayDelete: false,
      }),
    };
  });
}

test("an account without mail has no rail icon and no place in the Mail module", async ({ page }) => {
  await withSubscription(page);
  await page.goto("/");
  const rail = page.getByRole("group", { name: "Accounts" });
  await expect(rail.getByRole("button")).toHaveCount(2);
  await expect(rail.getByRole("button", { name: /Team Holidays/ })).toHaveCount(0);
  await expect(page.getByText("Team Holidays")).toHaveCount(0);
  // Its folders are never read.
  const read = (await argsOf(page, "listMailboxes")).map((a) => a[0]);
  expect(read).not.toContain(50);
});

test("the Calendar module lists the subscription under Subscriptions, read-only, with Refresh", async ({ page }) => {
  await withSubscription(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const group = page.locator("[data-subscriptions-group]");
  await expect(group).toHaveText(/Subscriptions/);
  const row = page.locator("[data-subscription='50']");
  await expect(row).toContainText("Team Holidays");
  await expect(row.getByRole("img", { name: "Read-only" })).toBeVisible();
  // It comes after the accounts' calendars.
  const order = await page.locator(".side .group").allInnerTexts();
  expect(order.at(-1)).toContain("Subscriptions");
  // Refresh from its menu fetches it at once.
  await row.getByRole("button", { name: "Actions for Team Holidays" }).click();
  await page.getByRole("menuitem", { name: "Refresh" }).click();
  await expect.poll(() => argsOf(page, "refreshSubscription")).toEqual([[50]]);
  // The right-click menu has the same item.
  await row.click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Refresh" })).toBeVisible();
  await page.keyboard.press("Escape");
});

test("a subscribed event opens read-only and cannot be deleted", async ({ page }) => {
  await withSubscription(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  // Today in the Day view, whatever day of the week today is.
  await page.getByRole("button", { name: "Day", exact: true }).click();
  const event = page.locator(".event", { hasText: "Synthetic holiday" }).first();
  await event.click();
  const popover = page.locator(".popover");
  await expect(popover.getByRole("button", { name: "Delete" })).toBeDisabled();
  await expect(popover.getByRole("button", { name: "Open" })).toBeVisible();
  await page.keyboard.press("Escape");
  await event.dispatchEvent("dblclick");
  await expect(page.getByRole("button", { name: "Close" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Save" })).toHaveCount(0);
  // The Delete command is off for it too.
  await page.getByRole("button", { name: "Close" }).click();
  await event.click();
  await page.keyboard.press("Escape");
  expect(await argsOf(page, "calendar.deleteEvent")).toEqual([]);
  expect(await argsOf(page, "calendar.moveEvent")).toEqual([]);
});

test("Add calendar, Subscribe from web…: the address is read before anything is saved", async ({ page }) => {
  await withSubscription(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.locator("[data-add-calendar]").click();
  await page.getByRole("menuitem", { name: "Subscribe from web…" }).click();
  const form = page.locator("[data-subscribe-form]");
  await expect(form.getByLabel("Calendar address")).toBeFocused();
  await form.getByLabel("Calendar address").fill(ADDRESS);
  await form.getByRole("button", { name: "Subscribe" }).click();
  await expect.poll(() => argsOf(page, "previewSubscription")).toEqual([[ADDRESS]]);
  await expect(form.locator("[data-subscribe-found]")).toContainText("12 events · Every 4 hours · cal.example.test");
  await expect(form.getByLabel("Name")).toHaveValue("Team Holidays");
  // The calendar's own turquoise proposes Teal.
  await expect(form.getByRole("radio", { name: "Teal" })).toHaveAttribute("aria-checked", "true");
  expect(await argsOf(page, "addSubscription")).toEqual([]);
  await form.getByLabel("Name").fill("Holidays");
  await form.getByRole("radio", { name: "Amber" }).click();
  await form.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => argsOf(page, "addSubscription")).toEqual([[ADDRESS, "Holidays", 3]]);
  await expect(form).toHaveCount(0);
});

test("a refused address says why and saves nothing", async ({ page }) => {
  await withSubscription(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides!.previewSubscription = () => {
      throw { kind: "other", message: "This address is not secure. Use an https address." };
    };
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.locator("[data-add-calendar]").click();
  await page.getByRole("menuitem", { name: "Subscribe from web…" }).click();
  const form = page.locator("[data-subscribe-form]");
  await form.getByLabel("Calendar address").fill("http://cal.example.test/a.ics");
  await form.getByRole("button", { name: "Subscribe" }).click();
  await expect(form.getByRole("alert")).toHaveText("This address is not secure. Use an https address.");
  await expect(form.getByRole("button", { name: "Save" })).toHaveCount(0);
  await form.getByRole("button", { name: "Cancel" }).click();
  await expect(form).toHaveCount(0);
  expect(await argsOf(page, "addSubscription")).toEqual([]);
});

test("Settings, Accounts: a subscription's row, Refresh now, Change address… and no mail actions", async ({ page }) => {
  await withSubscription(page);
  await page.goto("/?window=settings&page=accounts");
  const row = page.locator("[data-account-row='50']");
  await expect(row).toContainText("Calendar subscription · cal.example.test");
  await expect(row.locator("[data-server-settings]")).toHaveCount(0);
  const sheet = await openDetails(page, "Team Holidays", "Subscription");
  await expect(sheet.locator("[data-server-settings]")).toHaveCount(0);
  await sheet.getByRole("button", { name: "Refresh now" }).click();
  await expect.poll(() => argsOf(page, "refreshSubscription")).toEqual([[50]]);
  await expect(page.locator("[data-subscription-note]")).toContainText("Team Holidays was refreshed.");
  await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
  await row.getByRole("button", { name: "More actions for Team Holidays" }).click();
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem", { name: "Change address…" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Remove…" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: /Update password|Repair|Set as default|Sign in again/ })).toHaveCount(0);
  await menu.getByRole("menuitem", { name: "Change address…" }).click();
  const form = page.locator("[data-subscribe-form]");
  await form.getByLabel("Calendar address").fill("https://cal.example.test/new.ics");
  await form.getByRole("button", { name: "Check" }).click();
  await expect(form.locator("[data-subscribe-found]")).toContainText("12 events");
  await form.getByRole("button", { name: "Change address" }).click();
  await expect.poll(() => argsOf(page, "changeSubscriptionAddress")).toEqual([[50, "https://cal.example.test/new.ics"]]);
  // Only accounts with mail send messages.
  const picker = page.getByLabel("Send new messages from");
  await expect(picker.locator("option")).toHaveText(["Work (minh@example.test)", "Personal (minh@home.example.test)"]);
});

test("Settings: mail pages list only accounts with mail; removing a subscription says what goes", async ({ page }) => {
  await withSubscription(page);
  await page.goto("/?window=settings&page=accounts");
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Signatures" }).click();
  await expect(page.getByLabel("Account").locator("option")).toHaveText(["Work (minh@example.test)", "Personal (minh@home.example.test)"]);
  await page.goto("/?window=settings&page=accounts");
  const row = page.locator("[data-account-row='50']");
  await row.getByRole("button", { name: "More actions for Team Holidays" }).click();
  await page.getByRole("menuitem", { name: "Remove…" }).click();
  const confirm = page.getByRole("alertdialog", { name: "Remove account" });
  await expect(confirm).toContainText("Its events stored on this computer and its saved address are deleted. Nothing is sent anywhere.");
  await confirm.getByRole("button", { name: "Remove" }).click();
  await expect.poll(() => argsOf(page, "removeAccount")).toEqual([[50]]);
  expect(await argsOf(page, "listOutbox")).not.toContainEqual([50]);
});

test("Settings, Add account offers a calendar subscription", async ({ page }) => {
  await withSubscription(page);
  await page.goto("/?window=settings&page=accounts");
  await page.locator("[data-add-account]").click();
  await page.getByRole("radio", { name: "Calendar subscription" }).click();
  const form = page.locator("[data-subscribe-form]");
  await form.getByLabel("Calendar address").fill(ADDRESS);
  await form.getByRole("button", { name: "Subscribe" }).click();
  await form.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => argsOf(page, "addSubscription")).toEqual([[ADDRESS, "Team Holidays", 1]]);
});
