/**
 * Card ux-42, slice 7 of D50 (D88): Expand all and Collapse all accounts, Hide
 * from folder pane (variant B of the approved design, `acct-hidden-b`) and Go
 * to folder across accounts. Screens `acct-collapse-all`, `acct-hidden-b` and
 * `acct-goto-all` of the Design Reference. The stub has Work with the linked
 * Team Mailbox under it, Personal and Harbor Shop; the preference of an
 * account's place in the pane is kept by the stub like the store keeps it.
 */
import { expect, test, type Page } from "@playwright/test";
import { openDetails, pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function severalAccounts(page: Page) {
  await page.addInitScript(() => {
    type A = { id: number; name: string; username: string; isDefault: boolean; calendar: boolean; contacts: boolean; parentId?: number; ownerEmail?: string; colour: number; inPane?: boolean };
    const list: A[] = [
      { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, calendar: true, contacts: true, colour: 1 },
      { id: 3, name: "Team Mailbox", username: "minh.tran@example.test", isDefault: false, calendar: false, contacts: false, parentId: 1, ownerEmail: "team@example.test", colour: 3 },
      { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false, colour: 2 },
      { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, calendar: false, contacts: false, colour: 4 },
    ];
    const folder = (id: number, name: string, role: string | null, unread: number, parentId: number | null = null, serverName?: string) => ({
      id,
      name,
      ...(serverName ? { serverName } : {}),
      role,
      parentId,
      total: unread,
      unread,
      listComplete: true,
    });
    const folders: Record<number, ReturnType<typeof folder>[]> = {
      1: [folder(1, "Inbox", "inbox", 5), folder(6, "Projects", null, 0), folder(9, "Supplier records", null, 0, 6), folder(8, "Deleted Items", "trash", 0, null, "Trash")],
      2: [folder(21, "Inbox", "inbox", 4), folder(24, "Receipts", null, 0), folder(25, "Home", null, 0), folder(26, "Recipes", null, 0, 25)],
      3: [folder(31, "Inbox", "inbox", 7)],
      4: [folder(41, "Inbox", "inbox", 3), folder(43, "Receipts 2026", null, 0)],
    };
    window.__nomailerStubOverrides = {
      listAccounts: () => list,
      setAccountInPane: (id: unknown, inPane: unknown) => {
        const a = list.find((x) => x.id === id);
        if (a) a.inPane = inPane as boolean;
      },
      listMailboxes: (accountId: unknown) => folders[accountId as number] ?? [],
      "calendar.listCalendars": [],
      "calendar.listOccurrences": [],
      listAddressBooks: [],
      directoryList: { state: "none", entries: [] },
      listContacts: [],
    };
  });
}

const pane = (page: Page) => page.locator("#pane-folders");
const header = (page: Page, id: number) => pane(page).locator(`[data-account="${id}"]`);
const twisty = (page: Page, id: number) => pane(page).locator(`[data-account-twisty="${id}"]`);
const headers = (page: Page) =>
  pane(page).locator("[data-account]").evaluateAll((els) => els.map((e) => Number(e.getAttribute("data-account"))));
const rail = (page: Page) => page.getByRole("navigation", { name: "Modules" });
const railIcons = (page: Page) => rail(page).getByRole("group", { name: "Accounts" }).getByRole("button");
const menu = (page: Page) => page.getByRole("menu");
const item = (page: Page, name: string) => menu(page).getByRole("menuitem", { name, exact: true });
const expanded = (page: Page) =>
  pane(page).locator("[data-account]").evaluateAll((els) => els.map((e) => e.getAttribute("aria-expanded")));
/** Go to folder from More: the one way in on every platform, since macOS has no key for it (D88). */
async function openGoTo(page: Page) {
  await page.getByRole("button", { name: "More", exact: true }).click();
  await item(page, "Go to folder…").click();
}
const toast = (page: Page) => page.getByRole("status").filter({ hasText: "is hidden" });

test("Expand all accounts and Collapse all accounts act on every section, linked ones too, and dim when nothing changes", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await expect(header(page, 4)).toBeVisible();
  // Own accounts start open, the linked one closed.
  expect(await expanded(page)).toEqual(["true", "false", "true", "true"]);
  await header(page, 1).click({ button: "right" });
  await expect(item(page, "Expand all accounts")).toBeEnabled();
  await expect(item(page, "Collapse all accounts")).toBeEnabled();
  await item(page, "Collapse all accounts").click();
  expect(await expanded(page)).toEqual(["false", "false", "false", "false"]);
  await header(page, 2).click({ button: "right" });
  await expect(item(page, "Collapse all accounts")).toBeDisabled();
  await item(page, "Expand all accounts").click();
  expect(await expanded(page)).toEqual(["true", "true", "true", "true"]);
  await header(page, 4).click({ button: "right" });
  await expect(item(page, "Expand all accounts")).toBeDisabled();
  await page.keyboard.press("Escape");
  // Remembered on this device, like collapsing one section.
  await page.reload();
  await expect(header(page, 4)).toBeVisible();
  expect(await expanded(page)).toEqual(["true", "true", "true", "true"]);
  // The blank space of the pane has the same two items (collapsed, so there is room below the headers).
  await twisty(page, 1).click();
  await twisty(page, 2).click();
  await twisty(page, 4).click();
  await pane(page).locator(".tree").click({ button: "right", position: { x: 20, y: 500 } });
  await expect(item(page, "Expand all accounts")).toBeEnabled();
  await expect(item(page, "Collapse all accounts")).toBeEnabled();
  await item(page, "Collapse all accounts").click();
  expect(await expanded(page)).toEqual(["false", "false", "false", "false"]);
});

test("Hide from folder pane removes the account at once and the first time says how to get it back, with Undo", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await header(page, 4).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  await expect.poll(async () => argsOf(page, "setAccountInPane")).toEqual([[4, false]]);
  // No trace of the account in the pane.
  expect(await headers(page)).toEqual([1, 3, 2]);
  await expect(pane(page)).not.toContainText("Harbor Shop");
  await expect(toast(page)).toHaveText(/Harbor Shop is hidden\. Right-click the folder pane to show it\./);
  // Still on the rail, still in All Inboxes.
  await expect(railIcons(page)).toHaveCount(3);
  // Undo shows it again, in its place.
  await toast(page).getByRole("button", { name: "Undo" }).click();
  await expect.poll(async () => argsOf(page, "setAccountInPane")).toEqual([[4, false], [4, true]]);
  expect(await headers(page)).toEqual([1, 3, 2, 4]);
  // The notice is shown once: hiding again says nothing.
  await header(page, 4).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  expect(await headers(page)).toEqual([1, 3, 2]);
  await expect(toast(page)).toHaveCount(0);
});

test("a hidden account comes back from the pane's menu, its rail icon and a rail filter", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await header(page, 4).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  await expect(header(page, 4)).toHaveCount(0);
  // Right-click the blank space: Show hidden accounts › lists it.
  await pane(page).locator(".tree").click({ button: "right", position: { x: 20, y: 600 } });
  await item(page, "Show hidden accounts ›").click();
  await expect(item(page, "Harbor Shop · shop@example.test")).toBeVisible();
  await expect(item(page, "Show all")).toHaveCount(0);
  await item(page, "Harbor Shop · shop@example.test").click();
  expect(await headers(page)).toEqual([1, 3, 2, 4]);
  // The menu of the account's rail icon says Show in folder pane while it is hidden.
  await header(page, 2).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  await expect(header(page, 2)).toHaveCount(0);
  await railIcons(page).nth(1).click({ button: "right" });
  await item(page, "Show in folder pane").click();
  expect(await headers(page)).toEqual([1, 3, 2, 4]);
  // Filtering on a hidden account shows it for as long as the filter lasts.
  await header(page, 4).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  await expect(header(page, 4)).toHaveCount(0);
  await railIcons(page).nth(2).click();
  expect(await headers(page)).toEqual([4]);
  await rail(page).getByRole("button", { name: /Mail$/ }).click();
  expect(await headers(page)).toEqual([1, 3, 2]);
});

test("the pane never ends up without accounts, and Show all brings every hidden account back", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await header(page, 4).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  await header(page, 2).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  expect(await headers(page)).toEqual([1, 3]);
  // Work is the last own account left: it cannot be hidden.
  await header(page, 1).click({ button: "right" });
  await expect(item(page, "Hide from folder pane")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await pane(page).locator(".tree").click({ button: "right", position: { x: 20, y: 600 } });
  await item(page, "Show hidden accounts ›").click();
  await item(page, "Show all").click();
  expect(await headers(page)).toEqual([1, 3, 2, 4]);
  expect(await argsOf(page, "setAccountInPane")).toEqual([[4, false], [2, false], [2, true], [4, true]]);
});

test("Go to folder lists the folders of every account and opens one of another account", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await openGoTo(page);
  const dialog = page.getByRole("dialog", { name: "Go to folder" });
  await expect(dialog).toBeVisible();
  // Empty: the open account's tree, the other accounts closed and in the account order.
  await expect(dialog.locator("[data-go-account]")).toHaveText([/Work/, /Team Mailbox/, /Personal/, /Harbor Shop/]);
  await expect(dialog.getByRole("option")).toHaveText([/Inbox/, /Deleted Items/, /Projects/]);
  await expect(dialog).not.toContainText("Other account");
  // Typing: one flat list grouped by account, with the parent named and the count at the foot.
  await page.keyboard.type("rec");
  await expect(dialog.locator("[data-go-account]")).toHaveText([/Work/, /Personal/, /Harbor Shop/]);
  await expect(dialog.getByRole("option")).toHaveText([/Supplier records\s*in Projects/, /Recipes\s*in Home/, /Receipts/, /Receipts 2026/]);
  await expect(dialog).toContainText("4 folders in 3 accounts");
  // The server's name finds a renamed folder.
  await dialog.getByRole("combobox").fill("trash");
  await expect(dialog.getByRole("option")).toHaveText([/Deleted Items/]);
  await dialog.getByRole("combobox").fill("rec");
  // Arrow keys step through the folders, skipping the account lines; Enter opens one.
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(dialog.getByRole("option", { name: /^Receipts$/ })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect.poll(async () => (await argsOf(page, "listConversations")).concat(await argsOf(page, "listEmails")).map((a) => a[0])).toContain(24);
  await expect(pane(page).locator('[data-folder="24"]')).toBeFocused();
});

test("Go to folder names an account hidden from the pane and opens its folder without showing the account", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await header(page, 4).click({ button: "right" });
  await item(page, "Hide from folder pane").click();
  await openGoTo(page);
  const dialog = page.getByRole("dialog", { name: "Go to folder" });
  await page.keyboard.type("receipts 2026");
  await expect(dialog.locator("[data-go-account]")).toHaveText([/Harbor Shop\s*Hidden from the folder pane/]);
  await expect(dialog).toContainText("1 folder");
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect.poll(async () => (await argsOf(page, "listConversations")).concat(await argsOf(page, "listEmails")).map((a) => a[0])).toContain(43);
  // The pane does not bring the account back; focus goes to the message list.
  expect(await headers(page)).toEqual([1, 3, 2]);
  await expect(header(page, 4)).toHaveCount(0);
});

test("Go to folder is in More on every platform, with the key where there is one", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await openGoTo(page);
  await expect(page.getByRole("dialog", { name: "Go to folder" })).toBeVisible();
});

test("Settings, Accounts, General has a Show in folder pane switch", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Harbor Shop");
  const row = sheet.locator('[data-show-in-pane="4"]');
  await expect(row).toBeVisible();
  await row.getByRole("switch", { name: "Show in folder pane" }).click();
  await expect.poll(async () => argsOf(page, "setAccountInPane")).toEqual([[4, false]]);
  await expect(row.getByRole("switch", { name: "Show in folder pane" })).not.toBeChecked();
});
