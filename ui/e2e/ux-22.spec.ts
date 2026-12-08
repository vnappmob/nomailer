/**
 * Card ux-22: Outlook for Mac's keys for read, unread, flag, move and
 * navigation, the keys in menus and tooltips, and Settings > Keyboard
 * shortcuts. `navigator.platform` is set to a Mac before the app loads. WebKit
 * against the stub bridge with synthetic data; the native menu bar and the
 * real WKWebView are checked elsewhere (see the card's notes).
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate((m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args), method);

const ROWS = "button.row";

async function start(page: Page, platform = "MacIntel") {
  await page.addInitScript((p) => {
    Object.defineProperty(Navigator.prototype, "platform", { get: () => p, configurable: true });
  }, platform);
  await page.goto("/");
  await expect(page.locator(ROWS).first()).toBeVisible();
}

test("Cmd+T marks read and Shift+Cmd+T marks unread; Cmd+U still marks unread", async ({ page }) => {
  await start(page);
  await page.locator(ROWS).first().click();
  await page.waitForTimeout(500);
  const count = async () => (await argsOf(page, "setRead")).length;
  // The row is read once opened, so Shift+Cmd+T and Cmd+U make it unread and Cmd+T read again.
  let n = await count();
  for (const key of ["Meta+Shift+t", "Meta+t", "Meta+u", "Meta+t"]) {
    await page.keyboard.press(key);
    await expect.poll(count, key).toBeGreaterThan(n);
    n = await count();
  }
});

test("Ctrl+1 to Ctrl+5 and Ctrl+0 set the follow-up; Ctrl+5 never clears a flag", async ({ page }) => {
  await start(page);
  await page.locator(ROWS).first().click();
  const keys: [string, string][] = [["1", "today"], ["2", "tomorrow"], ["3", "thisWeek"], ["4", "nextWeek"], ["5", "noDate"], ["0", "complete"]];
  for (const [key] of keys) await page.keyboard.press(`Control+${key}`);
  const kinds = async () => (await argsOf(page, "setFollowUp")).map((a) => (a[1] as { kind: string }).kind);
  await expect.poll(kinds).toEqual(keys.map(([, k]) => k));
  // A second Ctrl+5 sets the same flag again instead of clearing it.
  await page.keyboard.press("Control+5");
  await page.keyboard.press("Control+5");
  await expect.poll(async () => (await kinds()).slice(-2)).toEqual(["noDate", "noDate"]);
});

test("Ctrl+6 and Ctrl+= open the Follow up box, the second with the reminder on", async ({ page }) => {
  await start(page);
  await page.locator(ROWS).first().click();
  await page.keyboard.press("Control+6");
  const dialog = page.getByRole("dialog", { name: "Custom follow-up" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("checkbox", { name: "Remind me" })).not.toBeChecked();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await page.keyboard.press("Control+=");
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("checkbox", { name: "Remind me" })).toBeChecked();
});

test("Shift+Cmd+M opens Move to folder; Ctrl+] and Ctrl+[ step through the list", async ({ page }) => {
  await start(page);
  await page.locator(ROWS).first().click();
  await page.keyboard.press("Meta+Shift+m");
  await expect(page.getByRole("dialog", { name: "Move to folder" })).toBeVisible();
  await page.keyboard.press("Escape");
  const selected = () => page.locator(`${ROWS}.active`).first().getAttribute("id");
  const first = await selected();
  await page.keyboard.press("Control+]");
  await expect.poll(selected).not.toBe(first);
  await page.keyboard.press("Control+[");
  await expect.poll(selected).toBe(first);
});

test("Option+Cmd+T asks before marking the open folder read", async ({ page }) => {
  await start(page);
  await page.locator(ROWS).first().click();
  await page.keyboard.press("Alt+Meta+t");
  const ask = page.getByRole("dialog", { name: "Mark all as read" });
  await expect(ask).toBeVisible();
  expect(await argsOf(page, "markMailboxRead")).toEqual([]);
  await ask.getByRole("button", { name: "Mark as read" }).click();
  await expect.poll(() => argsOf(page, "markMailboxRead")).toEqual([[1]]);
});

test("the keys do nothing while typing in the search box", async ({ page }) => {
  await start(page);
  await page.locator(ROWS).first().click();
  await page.waitForTimeout(500);
  const readBefore = await argsOf(page, "setRead");
  await page.getByRole("searchbox", { name: "Search mail, calendar and contacts" }).focus();
  for (const k of ["Meta+t", "Meta+Shift+t", "Control+5", "Control+6", "Alt+Meta+t"]) await page.keyboard.press(k);
  expect(await argsOf(page, "setRead")).toEqual(readBefore);
  expect(await argsOf(page, "setFollowUp")).toEqual([]);
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("the context menu and the command bar show the Mac keys", async ({ page }) => {
  await start(page);
  await page.locator(ROWS).first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  const sub = page.getByRole("menu", { name: "Follow up", exact: true });
  await expect(menu.getByRole("menuitem", { name: /^Mark as read/ })).toContainText("⌘T");
  await expect(menu.getByRole("menuitem", { name: /^Flag/ })).toContainText("⌃5");
  await expect(menu.getByRole("menuitem", { name: /^Move to/ })).toContainText("⇧⌘M");
  await menu.getByRole("menuitem", { name: /^Follow up/ }).click();
  await expect(sub.getByRole("menuitem", { name: /^Today/ })).toContainText("⌃1");
  await expect(sub.getByRole("menuitem", { name: /^Custom…/ })).toContainText("⌃6");
  await expect(sub.getByRole("menuitem", { name: /^Add reminder…/ })).toContainText("⌃=");
  await expect(sub.getByRole("menuitem", { name: /^Mark complete/ })).toContainText("⌃0");
  await page.keyboard.press("Escape");
  await expect(page.locator('button[data-command="read"]')).toHaveAttribute("title", /\(⇧?⌘T\)/);
  await expect(page.locator('button[title^="Flag ("]')).toHaveAttribute("title", "Flag (⌃5)");
});

test("Windows keeps its keys and shows no Mac keys", async ({ page }) => {
  await start(page, "Win32");
  await page.locator(ROWS).first().click();
  await page.keyboard.press("Control+5");
  await page.keyboard.press("Control+6");
  expect(await argsOf(page, "setFollowUp")).toEqual([]);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.locator(ROWS).first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await expect(menu.getByRole("menuitem", { name: /^Flag/ })).toContainText("Insert");
  await menu.getByRole("menuitem", { name: /^Follow up/ }).click();
  await expect(page.getByRole("menu", { name: "Follow up", exact: true }).getByRole("menuitem", { name: /^Today/ })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: /^Add reminder…/ })).toHaveCount(0);
});

test("Settings lists the shortcuts of both platforms, filters them and cannot change them", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubProps = { hasComposerWindow: false, "settings.window": false, "settings.hiddenPages": ["general", "notifications", "privacy", "import"], "settings.hidden": ["rename-account", "default-account", "updates", "licences"], "settings.passwordsKept": "memory" };
  });
  await start(page);
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Keyboard shortcuts", exact: true }).click();
  await expect(dialog.getByRole("heading", { name: "Keyboard shortcuts", level: 1 })).toBeVisible();
  const read = dialog.getByRole("row", { name: /^Mark as read/ });
  await expect(read).toContainText("⌘T");
  await expect(read).toContainText("Ctrl");
  await expect(dialog.getByRole("row", { name: /^Mark all as read/ })).toContainText("Not set");
  await dialog.getByRole("searchbox", { name: "Filter shortcuts" }).fill("⌃5");
  await expect(dialog.getByRole("row", { name: /^Flag, no date/ })).toBeVisible();
  await expect(dialog.getByRole("row", { name: /^Mark as read/ })).toHaveCount(0);
  await expect(dialog.getByText("Shortcuts can't be changed.")).toBeVisible();
});
