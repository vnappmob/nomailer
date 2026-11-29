/**
 * Card p4-12: "Recent mail" and "Upcoming events" in the contact detail, the
 * contact sort order, and the Calendar and Contacts pages of Settings, checked
 * in WebKit against the stub bridge (synthetic data only). The store queries
 * behind the two lists are covered by the store conformance tests.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

const stored = (page: Page, key: string) => page.evaluate((k) => localStorage.getItem(k), key);

async function openContacts(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect(page.getByText("Avery Example").first()).toBeVisible();
}

test("the contact detail lists recent mail and upcoming events and opens them", async ({ page }) => {
  await openContacts(page);
  await page.getByRole("button", { name: /Avery Example/ }).first().click();
  const mail = page.getByLabel("Recent mail");
  const events = page.getByLabel("Upcoming events");
  await expect(mail.getByText("Quarterly planning notes")).toBeVisible();
  await expect(events.getByText("Planning review")).toBeVisible();
  expect(await calls(page)).toContain("contactRecentMail");
  expect(await calls(page)).toContain("contactUpcomingEvents");

  await events.getByRole("button", { name: /Planning review/ }).click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");

  await page.getByRole("button", { name: "Contacts" }).first().click();
  await page.getByRole("button", { name: /Avery Example/ }).first().click();
  await page.getByLabel("Recent mail").getByRole("button", { name: /Quarterly planning notes/ }).click();
  // Back in Mail with the message open in the reader.
  await expect.poll(() => calls(page)).toContain("loadMessage");
  await expect(page.getByRole("heading", { name: "Quarterly planning notes" }).first()).toBeVisible();
});

test("a contact with nothing related says so", async ({ page }) => {
  await openContacts(page);
  await page.getByRole("button", { name: /Blake Example/ }).first().click();
  await expect(page.getByLabel("Upcoming events").getByText(/No upcoming events/)).toBeVisible();
});

test("the contact list follows the sort order from Settings, and so does the A to Z index", async ({ page }) => {
  await page.addInitScript(() => {
    const row = (id: number, name: string, given: string, surname: string) => ({ id, name, given, surname, subtitle: "" });
    window.__nomailerStubOverrides = {
      listContacts: [row(1, "Mia Brown", "Mia", "Brown"), row(2, "Noah Adams", "Noah", "Adams"), row(3, "Olga Chen", "Olga", "Chen")],
    };
  });
  await openContacts2(page);
  const names = () => page.locator("ul.people button.person .n").allTextContents();
  expect(await names()).toEqual(["Mia Brown", "Noah Adams", "Olga Chen"]);
  await expect(page.getByRole("button", { name: "Jump to M" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "Jump to A" })).toBeDisabled();

  await page.evaluate(() => localStorage.setItem("contactsSortBy", "last"));
  await page.reload();
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect(page.locator("ul.people button.person").first()).toBeVisible();
  expect(await names()).toEqual(["Noah Adams", "Mia Brown", "Olga Chen"]);
  await expect(page.getByRole("button", { name: "Jump to A" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "Jump to M" })).toBeDisabled();
});

async function openContacts2(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect(page.locator("ul.people button.person").first()).toBeVisible();
}

test("Settings > Contacts stores the sort order", async ({ page }) => {
  await page.goto("/?window=settings#contacts");
  await expect(page.getByRole("heading", { name: "Contacts" })).toBeVisible();
  await page.getByRole("radio", { name: "Last name" }).click();
  expect(await stored(page, "contactsSortBy")).toBe("last");
  await page.getByRole("radio", { name: "First name" }).click();
  expect(await stored(page, "contactsSortBy")).toBe("first");
});

test("Settings > Calendar stores work days, work hours and week numbers", async ({ page }) => {
  await page.goto("/?window=settings#calendar");
  await expect(page.getByRole("heading", { name: "Calendar" })).toBeVisible();
  // Defaults: Monday to Friday.
  await expect(page.getByRole("button", { name: "Saturday" })).toHaveAttribute("aria-pressed", "false");
  await expect(page.getByRole("button", { name: "Monday" })).toHaveAttribute("aria-pressed", "true");

  await page.getByRole("button", { name: "Saturday" }).click();
  await page.getByRole("button", { name: "Friday" }).click();
  expect(await stored(page, "calendarWorkDays")).toBe("1,2,3,4,6");

  const start = page.getByRole("combobox", { name: "Work day starts" });
  await start.fill("07:30");
  await start.press("Enter");
  await expect.poll(() => stored(page, "calendarWorkStart")).toBe("450");

  // An end before the start is refused and nothing is stored.
  const end = page.getByRole("combobox", { name: "Work day ends" });
  await end.fill("06:00");
  await end.press("Enter");
  await expect(page.getByRole("alert").filter({ hasText: "after its start" })).toBeVisible();
  expect(await stored(page, "calendarWorkEnd")).not.toBe("360");

  await page.getByRole("switch", { name: "Show week numbers" }).click();
  expect(await stored(page, "calendarWeekNumbers")).toBe("true");

  await page.getByRole("button", { name: "Restore" }).click();
  expect(await stored(page, "calendarWorkDays")).toBe("1,2,3,4,5");
  expect(await stored(page, "calendarWorkStart")).toBe("480");
  expect(await stored(page, "calendarWorkEnd")).toBe("1020");
});

test("the web Settings dialog changes the calendar the page shows, without a reload", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubProps = {
      hasComposerWindow: false,
      "calendar.reminders.inPage": true,
      "settings.window": false,
      "settings.hiddenPages": ["general", "notifications", "privacy", "import"],
      "settings.hidden": ["rename-account", "default-account", "updates", "licences"],
      "settings.passwordsKept": "memory",
    };
  });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /^Month/ }).first().click();

  await page.getByRole("button", { name: "More", exact: true }).first().click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("button", { name: "Calendar", exact: true }).click();
  await dialog.getByRole("switch", { name: "Show week numbers" }).click();
  expect(await stored(page, "calendarWeekNumbers")).toBe("true");
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(page.getByTitle("Week number").first()).toBeVisible();
});
