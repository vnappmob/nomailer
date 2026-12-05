/**
 * Card ux-28 (D87): Unread Mail in Search folders and the names of special
 * folders shown by role ("Unread Mail and the names of special folders" in
 * docs/02-architecture.md). The stub has one account whose server names its
 * special folders Sent, Archives, Spam and Trash, plus a user folder
 * "Deleted Items".
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function setup(page: Page, count = 1) {
  await page.addInitScript((count) => {
    const folder = (id: number, name: string, role: string | null, unread = 0) => ({
      id,
      name,
      role,
      parentId: null,
      total: unread,
      unread,
      listComplete: true,
    });
    const list = Array.from({ length: count }, (_, i) => ({
      id: i + 1,
      name: i === 0 ? "Personal" : `Account ${i + 1}`,
      username: i === 0 ? "minh@home.example.test" : `user${i + 1}@example.test`,
      isDefault: i === 0,
      calendar: false,
      contacts: false,
    }));
    const boxes = (n: number) => [
      folder(n * 100 + 1, "INBOX", "inbox", 4),
      folder(n * 100 + 2, "Drafts", "drafts", 1),
      folder(n * 100 + 3, "Sent", "sent"),
      folder(n * 100 + 4, "Archives", "archive"),
      folder(n * 100 + 5, "Spam", "junk", 9),
      folder(n * 100 + 6, "Trash", "trash"),
      folder(n * 100 + 7, "Receipts", null, 2),
      folder(n * 100 + 8, "Deleted Items", null),
    ];
    const row = (id: number, subject: string, accountId: number) => ({
      id,
      subject,
      from: [{ name: "Mai Vo", email: "mai@example.test" }],
      receivedAt: 1700000000 + id,
      unread: true,
      flagged: false,
      accountId,
    });
    window.__nomailerStubOverrides = {
      listAccounts: list,
      listMailboxes: (accountId: unknown) => boxes(accountId as number),
      listViewEmails: (_view: unknown, ids: unknown) =>
        (ids as number[]).flatMap((a) => [1, 2, 3, 4, 5, 6].map((i) => row(a * 10 + i, `Unread ${i} of ${a}`, a))),
      "calendar.listCalendars": [],
      "calendar.listOccurrences": [],
      listAddressBooks: [],
      directoryList: { state: "none", entries: [] },
      listContacts: [],
    };
  }, count);
}

const pane = (page: Page) => page.locator("#pane-folders");
const searches = (page: Page) => pane(page).getByRole("list", { name: "Search folders" });
const rail = (page: Page) => page.getByRole("navigation", { name: "Modules" });

test("special folders are shown by role, with the server's name in the tooltip", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  const names = pane(page).locator("[data-folder] .name");
  await expect(names).toContainText(["Unread Mail", "Flagged", "Inbox", "Drafts", "Sent Items", "Archive", "Junk Email", "Deleted Items", "Deleted Items", "Receipts"]);
  await expect(pane(page).locator('[data-folder="104"]')).toHaveAttribute("title", "Archive · Archives on the server");
  await expect(pane(page).locator('[data-folder="106"]')).toHaveAttribute("title", "Deleted Items · Trash on the server");
  // A user's folder with an Outlook name keeps it and is told apart by its tooltip.
  await expect(pane(page).locator('[data-folder="108"]')).toHaveAttribute("title", "Deleted Items · your folder");
  await expect(pane(page).locator('[data-folder="107"]')).not.toHaveAttribute("title", /.+/);
  await page.screenshot({ path: "test-results/ux-28-folder-names.png" });
});

test("Unread Mail is the first Search folder, with the account's unread count", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  const rows = searches(page).locator("[data-search]");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toHaveAttribute("data-search", "unread-mail");
  await expect(rows.nth(1)).toHaveAttribute("data-search", "flagged");
  // Inbox 4 and Receipts 2; Junk (9) and Drafts (1) are left out, so the count is the list's 6 rows.
  await expect(rows.nth(0).locator("[data-unread-mail-count]")).toHaveText("6");
  await expect(pane(page).locator('[data-folder="101"]')).toHaveClass(/active/);
  await rows.nth(0).click();
  await expect(rows.nth(0)).toHaveClass(/active/);
  await expect(page.getByRole("heading", { name: "Unread Mail" })).toBeVisible();
  // The folder that was open is no longer selected.
  await expect(pane(page).locator('[data-folder="101"]')).not.toHaveClass(/active/);
  const calls = await argsOf(page, "listViewEmails");
  expect(calls.at(-1)?.slice(0, 2)).toEqual(["unread", [1]]);
  await expect(page.locator("button.row")).toHaveCount(6);
  await page.waitForTimeout(500); // the row backgrounds fade
  await page.screenshot({ path: "test-results/ux-28-unread-mail.png" });
});

test("with several accounts Unread Mail is hidden until the rail filters one, then lists that account's", async ({ page }) => {
  await setup(page, 2);
  await page.goto("/");
  // All accounts shows its own Unread and Flagged.
  await expect(searches(page).locator("[data-search]")).toHaveCount(0);
  await rail(page).getByRole("group", { name: "Accounts" }).getByRole("button").nth(1).click();
  const row = searches(page).locator('[data-search="unread-mail"]');
  await expect(row).toHaveCount(1);
  await row.click();
  await expect(row).toHaveClass(/active/);
  const calls = await argsOf(page, "listViewEmails");
  expect(calls.at(-1)?.slice(0, 2)).toEqual(["unread", [2]]);
  // The filter stays, so the row stays.
  await expect(row).toHaveCount(1);
});

test("Unread Mail has a Filter without Unread and Read, and keeps its account through it", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await searches(page).locator('[data-search="unread-mail"]').click();
  await page.getByRole("button", { name: /^Filter/ }).click();
  await expect(page.getByRole("menuitemradio")).toHaveText([/All/, /Flagged/, /To me/, /Has attachments/]);
  await page.getByRole("menuitemradio", { name: "Flagged" }).click();
  const calls = await argsOf(page, "listViewEmails");
  expect(calls.at(-1)?.[1]).toEqual([1]);
  expect((calls.at(-1)?.[4] as { read: string }).read).toBe("flagged");
  await expect(page.getByRole("heading", { name: "Unread Mail" })).toBeVisible();
});

test("Mark all as read on Unread Mail marks the folders it lists, not Junk or Drafts", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await searches(page).locator('[data-search="unread-mail"]').click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark all as read" }).click();
  const ask = page.getByRole("dialog", { name: "Mark all as read" });
  await expect(ask).toContainText("all 6 unread messages in Unread Mail of Personal");
  await ask.getByRole("button", { name: "Mark as read" }).click();
  await expect.poll(async () => (await argsOf(page, "markMailboxRead")).map((a) => a[0]).sort()).toEqual([101, 107]);
});
