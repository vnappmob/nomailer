/** The main flows against the stub bridge: read, compose and send, calendar, Settings. */
import { expect, test } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";
import { expectMessageSandbox } from "./sandbox";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

test("read a message", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.getByText("Quarterly planning notes").last()).toBeVisible();
  await expect.poll(() => calls(page)).toContain("loadMessage");
  // Same origin for its height (D36, ux-06), never scripts.
  await expectMessageSandbox(page.locator("iframe.body").first());
});

test("compose and send", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "New message" }).first().click();
  await expect.poll(() => calls(page)).toContain("openComposer");
  // The shell opens the composer as a window of its own on this page.
  await page.goto("/?window=composer&draft=100");
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");
  await page.locator("#compose-subject").fill("Hello");
  await page.locator(".ProseMirror").fill("A synthetic message.");
  await page.getByRole("button", { name: /^Send/ }).click();
  await expect.poll(() => calls(page)).toContain("sendDraft");
});

test("create an event in the calendar editor", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /New event/ }).first().click();
  await page.getByRole("textbox", { name: /Title/ }).first().fill("Synthetic event");
  await page.getByRole("button", { name: /^Save/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
});

test("the Settings window opens its pages", async ({ page }) => {
  await page.goto("/?window=settings");
  await expect(page.getByRole("heading").first()).toBeVisible();
  await expect.poll(() => calls(page)).toContain("listAccounts");
});
