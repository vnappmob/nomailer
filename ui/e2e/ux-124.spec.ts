/**
 * Card ux-124: an account header of the Mail folder pane opens the account's
 * Inbox, only its chevron collapses and expands, and the account and folder
 * menus expand or collapse a whole tree. Screens `u124-head-click`,
 * `u124-head-hover`, `u124-acct-menu` and `u124-folder-menu` of the Design
 * Reference. WebKit against the stub bridge, synthetic data only.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

/**
 * Work: Inbox, Projects (Supplier records (2026)), Deleted Items; the linked
 * Team Mailbox under it, without an Inbox; Personal: Inbox, Home (Recipes);
 * Harbor Shop: Inbox and Receipts only.
 */
async function accounts(page: Page) {
  await page.addInitScript(() => {
    const list = [
      { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, calendar: true, contacts: true, colour: 1 },
      { id: 3, name: "Team Mailbox", username: "minh.tran@example.test", isDefault: false, calendar: false, contacts: false, parentId: 1, ownerEmail: "team@example.test", colour: 3 },
      { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false, colour: 2 },
      { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, calendar: false, contacts: false, colour: 4 },
    ];
    const f = (id: number, name: string, role: string | null, unread: number, parentId: number | null = null) => ({
      id, name, role, parentId, total: unread, unread, listComplete: true,
    });
    const folders: Record<number, ReturnType<typeof f>[]> = {
      1: [f(1, "Inbox", "inbox", 5), f(6, "Projects", null, 0), f(9, "Supplier records", null, 0, 6), f(10, "2026", null, 0, 9), f(8, "Deleted Items", "trash", 0)],
      2: [f(21, "Inbox", "inbox", 4), f(25, "Home", null, 0), f(26, "Recipes", null, 0, 25)],
      3: [f(33, "Shared notes", null, 1), f(32, "Contracts", null, 0)],
      4: [f(41, "Inbox", "inbox", 3), f(43, "Receipts 2026", null, 0)],
    };
    window.__nomailerStubOverrides = {
      listAccounts: () => list,
      listMailboxes: (accountId: unknown) => folders[accountId as number] ?? [],
      "calendar.listCalendars": [],
      "calendar.listOccurrences": [],
      listAddressBooks: [],
      directoryList: { state: "none", entries: [] },
      listContacts: [],
    };
  });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const pane = (page: Page) => page.locator("#pane-folders");
const header = (page: Page, id: number) => pane(page).locator(`[data-account="${id}"]`);
const twisty = (page: Page, id: number) => pane(page).locator(`[data-account-twisty="${id}"]`);
const folder = (page: Page, id: number) => pane(page).locator(`ul.account-folders [data-folder="${id}"]`);
const active = (page: Page) => pane(page).locator("ul.account-folders [data-folder].active");
const item = (page: Page, name: string) => page.getByRole("menu").getByRole("menuitem", { name, exact: true });

test("a click on a header opens that account's Inbox and expands a collapsed section", async ({ page }) => {
  await accounts(page);
  await expect(active(page)).toHaveAttribute("data-folder", "1");
  // An expanded account: its Inbox opens, the section stays expanded.
  await header(page, 2).click();
  await expect(active(page)).toHaveAttribute("data-folder", "21");
  await expect(page.locator(".list-head h1")).toHaveText("Inbox");
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "true");
  // Again on the same Inbox: nothing changes.
  await header(page, 2).click();
  await expect(active(page)).toHaveAttribute("data-folder", "21");
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "true");
  // A collapsed account: the Inbox opens and the section expands.
  await twisty(page, 4).click();
  await expect(header(page, 4)).toHaveAttribute("aria-expanded", "false");
  await header(page, 4).click();
  await expect(header(page, 4)).toHaveAttribute("aria-expanded", "true");
  await expect(active(page)).toHaveAttribute("data-folder", "41");
});

test("a linked mailbox without an Inbox opens its first folder", async ({ page }) => {
  await accounts(page);
  await expect(header(page, 3)).toHaveAttribute("aria-expanded", "false");
  await header(page, 3).click();
  await expect(header(page, 3)).toHaveAttribute("aria-expanded", "true");
  await expect(active(page)).toHaveAttribute("data-folder", "32");
});

test("the chevron collapses and expands without changing the selection, with a tooltip", async ({ page }) => {
  await accounts(page);
  await folder(page, 8).click();
  await expect(active(page)).toHaveAttribute("data-folder", "8");
  const box = await twisty(page, 2).boundingBox();
  expect(box!.width).toBeGreaterThanOrEqual(24);
  expect(box!.height).toBeGreaterThanOrEqual(24);
  await expect(twisty(page, 2)).toHaveAccessibleName("Collapse");
  await twisty(page, 2).hover();
  await expect(page.getByRole("tooltip").filter({ hasText: /^Collapse$/ })).toBeVisible();
  await twisty(page, 2).click();
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "false");
  await expect(folder(page, 21)).toHaveCount(0);
  await expect(twisty(page, 2)).toHaveAccessibleName("Expand");
  await twisty(page, 2).click();
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "true");
  await expect(active(page)).toHaveAttribute("data-folder", "8");
  // The chevron is not a Tab stop of its own.
  await expect(twisty(page, 2)).toHaveAttribute("tabindex", "-1");
});

test("on a focused header Enter and Space open the Inbox; Left and Right collapse and expand", async ({ page }) => {
  await accounts(page);
  await header(page, 2).focus();
  await page.keyboard.press("Enter");
  await expect(active(page)).toHaveAttribute("data-folder", "21");
  await header(page, 4).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(header(page, 4)).toHaveAttribute("aria-expanded", "false");
  await expect(active(page)).toHaveAttribute("data-folder", "21");
  await page.keyboard.press("ArrowRight");
  await expect(header(page, 4)).toHaveAttribute("aria-expanded", "true");
  await header(page, 4).focus();
  await page.keyboard.press("Space");
  await expect(active(page)).toHaveAttribute("data-folder", "41");
});

test("the account menu expands and collapses every folder of that account, dimmed when nothing would change", async ({ page }) => {
  await accounts(page);
  await header(page, 1).click({ button: "right" });
  await expect(item(page, "Expand all folders in Work")).toBeEnabled();
  await expect(item(page, "Collapse all folders in Work")).toBeDisabled();
  // In the group above the one of every account.
  const labels = await page.getByRole("menu").getByRole("menuitem").allTextContents();
  const at = (s: string) => labels.findIndex((l) => l.includes(s));
  expect(at("Collapse all folders in Work")).toBe(at("Expand all folders in Work") + 1);
  expect(at("Collapse other accounts")).toBe(at("Collapse all folders in Work") + 1);
  await item(page, "Expand all folders in Work").click();
  await expect(folder(page, 9)).toBeVisible();
  await expect(folder(page, 10)).toBeVisible();
  // The other accounts keep their state.
  await expect(folder(page, 26)).toHaveCount(0);

  await header(page, 1).click({ button: "right" });
  await expect(item(page, "Expand all folders in Work")).toBeDisabled();
  await expect(item(page, "Collapse all folders in Work")).toBeEnabled();
  await item(page, "Collapse all folders in Work").click();
  await expect(folder(page, 9)).toHaveCount(0);
  await expect(header(page, 1)).toHaveAttribute("aria-expanded", "true");

  // Remembered on this device.
  await page.reload();
  await expect(folder(page, 6)).toBeVisible();
  await expect(folder(page, 9)).toHaveCount(0);

  // Expand all on a collapsed section expands it as well.
  await twisty(page, 1).click();
  await header(page, 1).click({ button: "right" });
  await item(page, "Expand all folders in Work").click();
  await expect(header(page, 1)).toHaveAttribute("aria-expanded", "true");
  await expect(folder(page, 10)).toBeVisible();

  // No folder with subfolders: both dimmed.
  await header(page, 4).click({ button: "right" });
  await expect(item(page, "Expand all folders in Harbor Shop")).toBeDisabled();
  await expect(item(page, "Collapse all folders in Harbor Shop")).toBeDisabled();
});

test("the folder menu expands and collapses a folder's subtree; folders without subfolders have no such items", async ({ page }) => {
  await accounts(page);
  await folder(page, 6).click({ button: "right" });
  await expect(item(page, "Expand all subfolders")).toBeEnabled();
  await expect(item(page, "Collapse all subfolders")).toBeDisabled();
  const labels = await page.getByRole("menu").getByRole("menuitem").allTextContents();
  const at = (s: string) => labels.findIndex((l) => l.includes(s));
  expect(at("Expand all subfolders")).toBe(at("Add to Favourites") + 1);
  await item(page, "Expand all subfolders").click();
  await expect(folder(page, 10)).toBeVisible();

  // Collapsing around the open folder selects the folder that stays visible.
  await folder(page, 10).click();
  await folder(page, 6).click({ button: "right" });
  await expect(item(page, "Expand all subfolders")).toBeDisabled();
  await item(page, "Collapse all subfolders").click();
  await expect(folder(page, 9)).toHaveCount(0);
  await expect(active(page)).toHaveAttribute("data-folder", "6");
  // Every level was collapsed: opening Projects alone shows Supplier records closed.
  await folder(page, 6).locator(".ftw").click();
  await expect(folder(page, 9)).toBeVisible();
  await expect(folder(page, 10)).toHaveCount(0);

  // A subfolder with children of its own has the items too; a leaf does not.
  await folder(page, 9).click({ button: "right" });
  await expect(item(page, "Expand all subfolders")).toBeEnabled();
  await page.keyboard.press("Escape");
  await folder(page, 8).click({ button: "right" });
  await expect(item(page, "Mark all as read")).toBeVisible();
  await expect(item(page, "Expand all subfolders")).toHaveCount(0);
});
