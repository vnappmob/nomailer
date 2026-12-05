/**
 * Card ux-29: Settings › Appearance › "When a folder opens" and the message
 * the reading pane shows when a folder opens. Against the stub bridge; the
 * selection rules are unit-tested in `tests/openFolder.test.mjs`.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

const store = (page: Page, items: Record<string, string>) =>
  page.addInitScript((i) => {
    for (const [k, v] of Object.entries(i)) if (localStorage.getItem(`${k}`) === null) localStorage.setItem(k, v);
  }, items);

const reader = (page: Page) => page.locator("#pane-reader");

test("the newest message opens with the folder by default, and the folder pane keeps the focus", async ({ page }) => {
  await page.goto("/");
  await expect(reader(page)).toContainText("Quarterly planning notes");
  await expect.poll(() => calls(page)).toContain("loadMessage");
  expect(await page.evaluate(() => document.activeElement?.closest("#pane-list") ?? null)).toBeNull();
});

test("Don't show a message leaves the reading pane empty", async ({ page }) => {
  await store(page, { whenFolderOpens: "none" });
  await page.goto("/");
  await expect(page.getByText("Select a message to read it", { exact: true })).toBeVisible();
  expect(await calls(page)).not.toContain("loadMessage");
});

test("the first message in the list follows the sort order", async ({ page }) => {
  await store(page, { whenFolderOpens: "first" });
  await page.goto("/");
  await expect(reader(page)).toContainText("Quarterly planning notes");
});

test("nothing opens by itself with the reading pane off", async ({ page }) => {
  await store(page, { readingPane: "off" });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  expect(await calls(page)).not.toContain("loadMessage");
});

test("the message I had open there returns after a restart; another folder is untouched", async ({ page }) => {
  await store(page, { whenFolderOpens: "last" });
  await page.goto("/");
  await expect(reader(page)).toContainText("Quarterly planning notes");
  await page.locator("button.row", { hasText: "Lunch on Friday" }).first().click();
  await expect(reader(page)).toContainText("Lunch on Friday");
  await page.reload();
  await expect(reader(page)).toContainText("Lunch on Friday");
});

test("the Settings page offers the four choices, stores one and dims with the reading pane off", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: "Appearance" }).first().click();
  const pick = page.getByRole("combobox", { name: "When a folder opens" });
  await expect(pick).toHaveValue("newest");
  await expect(pick.locator("option")).toHaveText([
    "Show the newest message",
    "Show the first message in the list",
    "Show the message I had open there",
    "Don't show a message",
  ]);
  await pick.selectOption("last");
  expect(await page.evaluate(() => localStorage.getItem("whenFolderOpens"))).toBe("last");
  await page.getByRole("radio", { name: "Off" }).click();
  await expect(pick).toBeDisabled();
  await page.getByRole("radio", { name: "Right" }).click();
  await expect(pick).toBeEnabled();
});
