/**
 * Card ux-77: the modal standard ("Dialogs" in docs/06-design-system.md).
 * A dialog of each size is as wide as its class says (S 440, M 560, L 680,
 * XL 760 px), and a plain dialog has 24 px of padding. `NOMAILER_UX77_SHOTS`
 * (a directory) also saves a screenshot of each, for the card's before and
 * after pictures.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";

const env = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env;

async function widthOf(dialog: Locator): Promise<number> {
  await expect(dialog).toBeVisible();
  return Math.round((await dialog.boundingBox())!.width);
}

async function shoot(page: Page, name: string) {
  const dir = env.NOMAILER_UX77_SHOTS;
  if (dir) await page.screenshot({ path: `${dir}/${name}.png` });
}

test("S: Move to folder is 440 px wide with 24 px padding", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.keyboard.press("Meta+Shift+V");
  const dialog = page.getByRole("dialog", { name: "Move to folder" });
  expect(await widthOf(dialog)).toBe(440);
  expect(await dialog.evaluate((e) => getComputedStyle(e).paddingLeft)).toBe("24px");
  await shoot(page, "s-move-to-folder");
});

test("M: Create rule is 560 px wide", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click({ button: "right" });
  // Create rule… is under More › (card ux-112).
  await page.getByRole("menuitem", { name: /^More/ }).click();
  await page.getByRole("menuitem", { name: "Create rule…" }).click();
  const dialog = page.getByRole("dialog", { name: /Create rule/ });
  expect(await widthOf(dialog)).toBe(560);
  await shoot(page, "m-create-rule");
});

test("M: the Add account sheet is 560 px wide, its header and footer 24 px at the sides", async ({ page }) => {
  await page.goto("/?window=settings&page=accounts");
  await page.locator("[data-add-account]").click();
  const sheet = page.getByRole("dialog", { name: "Add your email account" });
  expect(await widthOf(sheet)).toBe(560);
  expect(await sheet.locator(".hd").evaluate((e) => getComputedStyle(e).paddingLeft)).toBe("24px");
  expect(await sheet.locator(".sft").evaluate((e) => getComputedStyle(e).paddingRight)).toBe("24px");
  await shoot(page, "m-add-account");
});

test("L: Account details is 680 px wide", async ({ page }) => {
  await page.goto("/?window=settings#server-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  expect(await widthOf(sheet)).toBe(680);
  await shoot(page, "l-account-details");
});

test("XL: the event editor is 760 px wide", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /New event/ }).first().click();
  const dialog = page.getByRole("dialog", { name: "New event" });
  expect(await widthOf(dialog)).toBe(760);
  await shoot(page, "xl-event-editor");
});
