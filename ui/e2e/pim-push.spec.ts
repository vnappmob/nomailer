/**
 * Card p4-10: when push syncs only the calendars or the contacts of an
 * account, the shell emits `pim-changed`, and the Calendar and Contacts
 * modules read the store again ("Push for calendars and contacts" in
 * docs/02-architecture.md). The stub bridge stands in for the shell.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

const count = async (page: Page, method: string) => (await calls(page)).filter((m) => m === method).length;

async function emit(page: Page, payload: { accountId: number; calendar: boolean; contacts: boolean }) {
  await page.evaluate((p) => window.__nomailerStub?.emit("onPimChanged", p), payload);
}

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
});

test("the Calendar module reads the store again after a calendar push sync", async ({ page }) => {
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.waitForTimeout(300);
  const before = await count(page, "calendar.listOccurrences");

  // A contacts-only sync leaves the calendar alone.
  await emit(page, { accountId: 1, calendar: false, contacts: true });
  await page.waitForTimeout(300);
  expect(await count(page, "calendar.listOccurrences")).toBe(before);

  await emit(page, { accountId: 1, calendar: true, contacts: false });
  await expect.poll(() => count(page, "calendar.listOccurrences")).toBeGreaterThan(before);
});

test("the Contacts module reads the store again after a contacts push sync", async ({ page }) => {
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect(page.getByRole("toolbar", { name: "Contact commands" })).toBeVisible();
  await expect.poll(() => calls(page)).toContain("listAddressBooks");
  await page.waitForTimeout(300);
  const before = await count(page, "listAddressBooks");

  // A calendar-only sync leaves the contacts alone.
  await emit(page, { accountId: 1, calendar: true, contacts: false });
  await page.waitForTimeout(300);
  expect(await count(page, "listAddressBooks")).toBe(before);

  // Any account: the module lists every account's address books.
  await emit(page, { accountId: 2, calendar: false, contacts: true });
  await expect.poll(() => count(page, "listAddressBooks")).toBeGreaterThan(before);
});
