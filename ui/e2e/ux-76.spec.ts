/**
 * Card ux-76: the unread counts follow the user's changes at once. A change
 * to messages of several accounts in a unified view reads every account's
 * folders again, so the All Inboxes and Unread counts and each account's
 * mark on the rail drop with the messages, not only the current account's.
 * The stub answers every count from the same rows that `setRead` changes.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

async function twoAccounts(page: Page) {
  await page.addInitScript(() => {
    // Opening a message leaves it unread, so only the command marks it.
    localStorage.setItem("markReadAfter", "-1");
    localStorage.setItem("groupByConversation", "false");
    const now = Math.floor(Date.now() / 1000);
    const rows = [
      { id: 101, accountId: 1, folder: 1, subject: "Q4 vendor review", hoursAgo: 1, unread: true },
      { id: 102, accountId: 1, folder: 1, subject: "Delivery dates", hoursAgo: 3, unread: true },
      { id: 201, accountId: 2, folder: 21, subject: "Your statement is ready", hoursAgo: 2, unread: true },
      { id: 202, accountId: 2, folder: 21, subject: "Photos from Sunday", hoursAgo: 4, unread: true },
    ];
    const folders: Record<number, [number, string, string][]> = {
      1: [[1, "Inbox", "inbox"]],
      2: [[21, "Inbox", "inbox"]],
    };
    const listed = (r: (typeof rows)[number]) => ({
      id: r.id,
      accountId: r.accountId,
      subject: r.subject,
      from: [{ name: "Lan Nguyen", email: "lan@example.test" }],
      receivedAt: now - r.hoursAgo * 3600,
      unread: r.unread,
      flagged: false,
      preview: "Synthetic.",
    });
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: false, contacts: false },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false },
      ],
      listMailboxes: (accountId: unknown) =>
        (folders[accountId as number] ?? []).map(([id, name, role]) => ({
          id,
          name,
          role,
          parentId: null,
          total: rows.filter((r) => r.folder === id).length,
          unread: rows.filter((r) => r.folder === id && r.unread).length,
          listComplete: true,
        })),
      listEmails: (folder: unknown, offset: unknown) =>
        offset === 0
          ? rows.filter((r) => r.folder === folder).map(({ accountId: _a, ...r }) => listed({ ...r, accountId: 0 }))
          : [],
      listViewEmails: (view: unknown, accountIds: unknown, offset: unknown) =>
        offset === 0
          ? rows
              .filter((r) => (accountIds as number[]).includes(r.accountId) && (view !== "unread" || r.unread))
              .sort((a, b) => a.hoursAgo - b.hoursAgo)
              .map(listed)
          : [],
      setRead: (id: unknown, read: unknown) => {
        const r = rows.find((x) => x.id === id);
        if (r) r.unread = !read;
      },
    };
  });
}

const unified = (page: Page) =>
  page.getByRole("navigation", { name: "Mailboxes" }).getByRole("list", { name: "All accounts" });

test("marking messages of two accounts read lowers every account's count at once", async ({ page }) => {
  await twoAccounts(page);
  await page.goto("/");
  const allInboxes = unified(page).getByRole("button", { name: /All Inboxes/ });
  await expect(allInboxes).toHaveText(/All Inboxes\s*4$/);
  await allInboxes.click();
  await page.locator("#row-101").click();
  await page.locator("#row-201").click({ modifiers: ["Meta"] });
  await page.locator(".summary").getByRole("button", { name: "Mark as read" }).click();
  await expect(allInboxes).toHaveText(/All Inboxes\s*2$/);
  await expect(unified(page).getByRole("button", { name: /Unread/ })).toHaveText(/Unread\s*2$/);
  // Each account's mark on the rail: one unread message left in each.
  await expect(page.getByRole("button", { name: /^Work · .*, 1 unread$/ })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Personal · .*, 1 unread$/ })).toBeVisible();
});
