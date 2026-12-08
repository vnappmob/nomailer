/**
 * Card p4-19: folder and list housekeeping in WebKit against the stub bridge
 * (synthetic data only): the folder menu with its confirmations, the sort
 * menu, Junk on a message, and saved searches. The queue operations behind
 * them are covered by the Rust tests.
 */
import { expect, test, type Page } from "@playwright/test";

const withJunk = () => {
  window.__nomailerStubOverrides = {
    listMailboxes: [
      { id: 1, name: "Inbox", role: "inbox", parentId: null, total: 3, unread: 1, listComplete: true },
      { id: 5, name: "Deleted Items", role: "trash", parentId: null, total: 12, unread: 0, listComplete: true },
      { id: 6, name: "Projects", role: null, parentId: null, total: 0, unread: 0, listComplete: true },
      { id: 7, name: "Junk Email", role: "junk", parentId: null, total: 2, unread: 0, listComplete: true },
    ],
  };
};

async function start(page: Page) {
  await page.addInitScript(withJunk);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

/** The arguments of the last call of `method` to the stub bridge. */
const lastArgs = (page: Page, method: string) =>
  page.evaluate((m) => {
    const all = (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m);
    return all.length === 0 ? null : all[all.length - 1]!.args;
  }, method);

const folder = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Mailboxes" }).locator("ul.account-folders button[data-folder]", { hasText: name });

test("a folder is renamed, marked read and deleted into Deleted Items from its menu", async ({ page }) => {
  await start(page);
  await folder(page, "Projects").click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Folder actions" });
  await expect(menu.getByRole("menuitem", { name: "Rename folder…" })).toBeVisible();
  await menu.getByRole("menuitem", { name: "Rename folder…" }).click();
  const dialog = page.getByRole("dialog", { name: "Rename folder" });
  await expect(dialog.getByLabel("Folder name")).toHaveValue("Projects");
  await dialog.getByLabel("Folder name").fill("Clients");
  await dialog.getByLabel("Folder name").press("Enter");
  await expect.poll(() => lastArgs(page, "renameMailbox")).toEqual([6, "Clients"]);
  await expect(dialog).toBeHidden();

  await folder(page, "Projects").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Delete folder…" }).click();
  const ask = page.getByRole("dialog", { name: "Delete folder" });
  await expect(ask).toContainText("Move the folder “Projects” and everything in it to Deleted Items?");
  await ask.getByRole("button", { name: "Delete" }).click();
  await expect.poll(() => lastArgs(page, "deleteMailbox")).toEqual([6]);
});

test("standard folders offer no rename or delete; Deleted Items can be emptied after a confirmation", async ({ page }) => {
  await start(page);
  await folder(page, "Inbox").click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Folder actions" });
  await expect(menu.getByRole("menuitem", { name: "Mark all as read" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Rename folder…" })).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: "Empty folder…" })).toHaveCount(0);
  await menu.getByRole("menuitem", { name: "Mark all as read" }).click();
  await expect.poll(() => lastArgs(page, "markMailboxRead")).toEqual([1]);

  await folder(page, "Deleted Items").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Empty folder…" }).click();
  const ask = page.getByRole("alertdialog", { name: "Empty Deleted Items" });
  await expect(ask).toContainText("Permanently delete 12 messages in Deleted Items? This can't be undone.");
  // Cancel has the focus, so Enter does not delete.
  await expect(ask.getByRole("button", { name: "Cancel" })).toBeFocused();
  await ask.getByRole("button", { name: "Empty folder" }).click();
  await expect.poll(() => lastArgs(page, "emptyMailbox")).toEqual([5]);
});

test("the list is sorted from its header and the order is kept", async ({ page }) => {
  // The message list; the conversation view is covered by ux-19.spec.ts.
  await page.addInitScript(() => localStorage.setItem("groupByConversation", "false"));
  await start(page);
  await page.getByRole("button", { name: /^By Date/ }).click();
  await page.getByRole("menu", { name: "Sort by" }).getByRole("menuitem", { name: "From" }).click();
  await expect.poll(() => lastArgs(page, "listEmails")).toEqual([1, 0, 200, { key: "from", descending: false, read: "all" }]);
  await expect(page.getByRole("button", { name: /^By From/ })).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("listSort"))).toBe('{"key":"from","descending":false}');
  await page.reload();
  await expect(page.getByRole("button", { name: /^By From/ })).toBeVisible();
});

test("Junk moves a message from its menu", async ({ page }) => {
  await start(page);
  await page.locator("button.row").first().click({ button: "right" });
  // Junk › opens beside the menu (card ux-112).
  await page.getByRole("menuitem", { name: /^Junk/ }).click();
  await page.getByRole("menuitem", { name: "Mark as junk" }).click();
  await expect.poll(() => lastArgs(page, "markJunk")).toEqual([11, 1, true]);
});

test("Flagged is a built-in search folder and a search can be saved", async ({ page }) => {
  await start(page);
  const searches = page.getByRole("list", { name: "Search folders" });
  await searches.getByRole("button", { name: "Flagged" }).click();
  await expect.poll(() => lastArgs(page, "searchLocal")).toEqual([1, "", { flagged: true }]);

  // Typing now would narrow Flagged further; a new search starts after Clear.
  await page.getByRole("button", { name: "Clear", exact: true }).click();
  await page.getByRole("searchbox", { name: /Search mail/ }).fill("from:avery budget");
  await expect.poll(() => lastArgs(page, "searchLocal")).toEqual([1, "from:avery budget", {}]);
  await page.getByRole("button", { name: "Save search" }).click();
  const dialog = page.getByRole("dialog", { name: "Save search" });
  await dialog.getByLabel("Name").fill("Avery's budget");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(searches.getByRole("button", { name: "Avery's budget" })).toBeVisible();
  const saved = await page.evaluate(() => JSON.parse(localStorage.getItem("savedSearches:1") ?? "[]"));
  expect(saved).toHaveLength(1);
  expect(saved[0]).toMatchObject({ name: "Avery's budget", text: "from:avery budget" });
});
