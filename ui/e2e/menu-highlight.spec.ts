/**
 * Menu highlight: a menu opened with the pointer shows no highlighted item
 * until the pointer is on one; a menu opened from the keyboard highlights its
 * first item. Hover and click stay the browser's own, so choosing an item
 * with the pointer always works.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

/** Whether an item is drawn highlighted (the accent background). */
async function lit(item: Locator): Promise<boolean> {
  return item.evaluate((el) => {
    const bg = getComputedStyle(el).backgroundColor;
    return bg !== "rgba(0, 0, 0, 0)" && bg !== "transparent";
  });
}

async function litCount(menu: Locator): Promise<number> {
  let n = 0;
  for (const item of await menu.getByRole("menuitem").all()) if (await lit(item)) n++;
  return n;
}

test("a menu opened with the pointer has no highlighted item until one is hovered, and a click chooses it", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await expect(menu).toBeVisible();
  await page.mouse.move(0, 0);
  // Long enough for a fade-in to have shown if the first item were lit.
  await page.waitForTimeout(300);
  expect(await litCount(menu)).toBe(0);

  const second = menu.getByRole("menuitem").nth(1);
  await second.hover();
  // Buttons fade their background in (a short transition), so wait for it.
  await expect.poll(() => lit(second)).toBe(true);
  await expect.poll(() => litCount(menu)).toBe(1);

  const markRead = menu.getByRole("menuitem", { name: /^Mark as (read|unread)/ });
  await markRead.hover();
  await expect.poll(() => litCount(menu)).toBe(1);
  await markRead.click();
  await expect(menu).toHaveCount(0);
});

test("Escape closes a pointer-opened menu", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await expect(menu).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
});

test("the arrow keys light one item at a time in a pointer-opened menu", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await page.mouse.move(0, 0);
  await page.keyboard.press("ArrowDown");
  await expect.poll(() => litCount(menu)).toBe(1);
  await page.keyboard.press("ArrowDown");
  await expect.poll(() => litCount(menu)).toBe(1);
});
