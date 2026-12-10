/**
 * Card ux-123: the standard button style (`:where(button)` in app.css) sets
 * `display`, and any author `display` beats the browser's own rule for the
 * `hidden` attribute. The hidden submit button at the foot of the Server tab's
 * form (Enter in a field runs Test) therefore showed as an empty full-width
 * button. Elements with `hidden` must never be shown.
 */
import { expect, test } from "@playwright/test";

test("ux-123: no element with the hidden attribute is shown in the Server tab", async ({ page }) => {
  await page.goto("/?window=settings&page=accounts");
  await page.locator("[data-account-row]").first().click();
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await sheet.getByRole("tab", { name: "Server" }).click();
  await expect(sheet.locator("[data-save-settings], [data-save-password], [data-details-done]").first()).toBeVisible();
  const shown = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>("[hidden]")].filter((e) => getComputedStyle(e).display !== "none").map((e) => e.outerHTML.slice(0, 120)),
  );
  expect(shown).toEqual([]);
});
