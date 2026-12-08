/**
 * Card ux-69: folders with subfolders collapse and expand in the folder pane
 * and in Move to folder (screens `mail-drag` and `mail-move-dialog` of the
 * Design Reference). WebKit against the stub bridge, synthetic data only.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

/** Inbox (2 unread); Work (Alpha (Deep, 4 unread), Beta); Zed. */
function tree() {
  const f = (id: number, name: string, role: string | null, parentId: number | null, unread = 0) => ({
    id, name, role, parentId, total: unread, unread, listComplete: true,
  });
  window.__nomailerStubOverrides = {
    listMailboxes: [
      f(1, "Inbox", "inbox", null, 2),
      f(5, "Deleted Items", "trash", null),
      f(10, "Work", null, null),
      f(11, "Alpha", null, 10, 1),
      f(12, "Deep", null, 11, 4),
      f(13, "Beta", null, 10),
      f(14, "Zed", null, null),
    ],
  };
}

async function start(page: Page) {
  await page.addInitScript(tree);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const pane = (page: Page) => page.locator("#pane-folders");
const folder = (page: Page, id: number) => pane(page).locator(`ul.account-folders [data-folder="${id}"]`);
const twisty = (page: Page, id: number) => folder(page, id).locator(".ftw");
const names = (page: Page) =>
  pane(page).locator("ul.account-folders [data-folder] .name").evaluateAll((els) => els.map((e) => e.textContent));

test("folders with subfolders start closed, with an arrow; others keep an empty slot", async ({ page }) => {
  await start(page);
  expect(await names(page)).toEqual(["Inbox", "Deleted Items", "Work", "Zed"]);
  await expect(folder(page, 10)).toHaveAttribute("aria-expanded", "false");
  await expect(twisty(page, 10)).toHaveAttribute("data-twisty", "closed");
  await expect(folder(page, 1)).not.toHaveAttribute("aria-expanded", /.*/);
  // Names stay aligned: the slot is as wide with or without an arrow.
  const a = await folder(page, 1).locator(".name").boundingBox();
  const b = await folder(page, 10).locator(".name").boundingBox();
  expect(Math.abs(a!.x - b!.x)).toBeLessThan(1);
});

test("the arrow opens and closes; the name selects without toggling", async ({ page }) => {
  await start(page);
  await twisty(page, 10).click();
  expect(await names(page)).toEqual(["Inbox", "Deleted Items", "Work", "Alpha", "Beta", "Zed"]);
  await expect(twisty(page, 10)).toHaveAttribute("data-twisty", "open");
  // The arrow does not select the folder.
  await expect(folder(page, 1)).toHaveClass(/active/);
  await folder(page, 10).locator(".name").click();
  await expect(folder(page, 10)).toHaveClass(/active/);
  expect(await names(page)).toContain("Alpha");
  await twisty(page, 10).click();
  expect(await names(page)).toEqual(["Inbox", "Deleted Items", "Work", "Zed"]);
  // Double-click on the name toggles, as in Outlook.
  await folder(page, 10).locator(".name").dblclick();
  expect(await names(page)).toContain("Beta");
});

test("a closed folder counts the unread mail under it; open, only its own", async ({ page }) => {
  await start(page);
  await expect(folder(page, 10).locator(".count")).toHaveText("5");
  await expect(folder(page, 10).locator(".count")).toHaveAttribute("title", "5 unread in subfolders");
  await twisty(page, 10).click();
  await expect(folder(page, 10).locator(".count")).toHaveCount(0);
  await expect(folder(page, 11).locator(".count")).toHaveText("5");
  await twisty(page, 11).click();
  await expect(folder(page, 11).locator(".count")).toHaveText("1");
  await expect(folder(page, 12).locator(".count")).toHaveText("4");
});

test("Right and Left open, close and walk the tree", async ({ page }) => {
  await start(page);
  await folder(page, 10).focus();
  await page.keyboard.press("ArrowLeft");
  expect(await names(page)).toEqual(["Inbox", "Deleted Items", "Work", "Zed"]);
  await page.keyboard.press("ArrowRight");
  expect(await names(page)).toContain("Alpha");
  await page.keyboard.press("ArrowRight");
  await expect(folder(page, 11)).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(folder(page, 12)).toBeFocused();
  // Deep has no subfolders: Left goes to the parent, which Left then closes.
  await page.keyboard.press("ArrowLeft");
  await expect(folder(page, 11)).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  expect(await names(page)).not.toContain("Deep");
  await page.keyboard.press("ArrowLeft");
  await expect(folder(page, 10)).toBeFocused();
});

test("closing a folder that holds the open folder opens the closed one", async ({ page }) => {
  await start(page);
  await twisty(page, 10).click();
  await folder(page, 13).click();
  await expect(folder(page, 13)).toHaveClass(/active/);
  await twisty(page, 10).click();
  await expect(folder(page, 10)).toHaveClass(/active/);
});

test("the state survives a reload and is only on this device", async ({ page }) => {
  await start(page);
  await twisty(page, 10).click();
  await twisty(page, 11).click();
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("nomailer.folderTree") ?? "{}"))).toEqual({ 10: true, 11: true });
  await page.reload();
  await expect(page.locator("button.row").first()).toBeVisible();
  expect(await names(page)).toEqual(["Inbox", "Deleted Items", "Work", "Alpha", "Deep", "Beta", "Zed"]);
  const writes = await page.evaluate(() => (window.__nomailerStub?.calls ?? []).map((c) => c.method).filter((m) => /^(create|rename|move|delete|empty)(Mailbox|Folder)/i.test(m)));
  expect(writes).toEqual([]);
});

test("while dragging mail, a closed folder opens after about a second", async ({ page }) => {
  await start(page);
  const row = page.locator("button.row").first();
  const a = await row.boundingBox();
  const t = await folder(page, 10).boundingBox();
  await page.mouse.move(a!.x + a!.width / 2, a!.y + a!.height / 2);
  await page.mouse.down();
  // Sideways first: a mostly vertical move would select a range (card ux-109).
  await page.mouse.move(a!.x + a!.width / 2 - 8, a!.y + a!.height / 2 - 3, { steps: 3 });
  await page.mouse.move(t!.x + t!.width / 2, t!.y + t!.height / 2, { steps: 12 });
  expect(await names(page)).not.toContain("Alpha");
  await page.waitForTimeout(500);
  expect(await names(page)).not.toContain("Alpha");
  await expect.poll(() => names(page), { timeout: 3000 }).toContain("Alpha");
  // It stays open after the drop; a quick pass over another closed folder does not open it.
  await page.mouse.up();
  expect(await names(page)).toContain("Beta");
});

test("a quick pass over a closed folder does not open it", async ({ page }) => {
  await start(page);
  const row = page.locator("button.row").first();
  const a = await row.boundingBox();
  const t = await folder(page, 10).boundingBox();
  await page.mouse.move(a!.x + a!.width / 2, a!.y + a!.height / 2);
  await page.mouse.down();
  // Sideways first: a mostly vertical move would select a range (card ux-109).
  await page.mouse.move(a!.x + a!.width / 2 - 8, a!.y + a!.height / 2 - 3, { steps: 3 });
  await page.mouse.move(t!.x + t!.width / 2, t!.y + t!.height / 2, { steps: 6 });
  await page.mouse.move(t!.x + t!.width / 2, t!.y + t!.height * 3, { steps: 4 });
  await page.waitForTimeout(1300);
  await page.mouse.up();
  expect(await names(page)).not.toContain("Alpha");
});

test("Move to folder has the same arrows, remembered with the pane", async ({ page }) => {
  await start(page);
  await twisty(page, 10).click();
  await page.locator("button.row").first().click();
  await page.keyboard.press("Meta+Shift+V");
  const dialog = page.getByRole("dialog", { name: "Move to folder" });
  await expect(dialog).toBeVisible();
  const options = () => dialog.getByRole("option").locator(".name").evaluateAll((els) => els.map((e) => e.textContent));
  // The pane has Work open; Alpha stays closed.
  expect(await options()).toEqual(["Inbox", "Deleted Items", "Work", "Alpha", "Beta", "Zed"]);
  await dialog.locator("#move-11 .ftw").click();
  expect(await options()).toContain("Deep");
  await dialog.locator("#move-11 .ftw").click();
  expect(await options()).not.toContain("Deep");
  // The keyboard works from the search box: choose Work, close it, open it again.
  await dialog.locator("#move-10").click();
  await page.keyboard.press("ArrowLeft");
  expect(await options()).toEqual(["Inbox", "Deleted Items", "Work", "Zed"]);
  await page.keyboard.press("ArrowRight");
  expect(await options()).toContain("Alpha");
  // A search shows every match without arrows.
  await dialog.getByRole("combobox").fill("deep");
  expect(await options()).toEqual(["Work", "Alpha", "Deep"]);
  await expect(dialog.locator(".ftw.has")).toHaveCount(0);
  await dialog.getByRole("combobox").fill("");
  expect(await options()).toContain("Alpha");
  // Closing a folder that holds the choice moves the choice to it.
  await dialog.locator("#move-11").click();
  await dialog.locator("#move-11 .ftw").click();
  await dialog.locator("#move-10 .ftw").click();
  await expect(dialog.locator("#move-10")).toHaveAttribute("aria-selected", "true");
  // The pane follows, because the state is shared.
  await page.keyboard.press("Escape");
  expect(await names(page)).toEqual(["Inbox", "Deleted Items", "Work", "Zed"]);
});
