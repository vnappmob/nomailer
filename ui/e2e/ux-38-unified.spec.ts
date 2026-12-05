/**
 * Card ux-38, slice 4 (D50): the "All accounts" section of the folder pane
 * with All Inboxes, Unread and Flagged, the account marks on their rows and
 * the rules for actions across accounts ("Unified views" in
 * docs/02-architecture.md). The stub has Work (Inbox, Archive, Deleted
 * Items), Personal (Inbox, Deleted Items, no Archive), the linked Team
 * Mailbox under Work, and Harbor Shop (Inbox only).
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock, noAutoOpen } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/**
 * Several accounts with messages in their folders. Every answer is computed
 * from the same rows, so the folder counts, the folder lists, the views and
 * the reading pane agree; `conversations` keeps the conversation view on.
 */
async function severalAccounts(page: Page, options: { conversations?: boolean } = {}) {
  await page.addInitScript((conversations) => {
    localStorage.setItem("groupByConversation", conversations ? "true" : "false");
    const now = Math.floor(Date.now() / 1000);
    type Row = {
      id: number;
      accountId: number;
      folder: number;
      subject: string;
      from: { name: string; email: string }[];
      receivedAt: number;
      unread: boolean;
      flagged: boolean;
      preview: string;
    };
    const row = (id: number, accountId: number, folder: number, subject: string, sender: string, hoursAgo: number, extra: Partial<Row> = {}): Row => ({
      id,
      accountId,
      folder,
      subject,
      from: [{ name: sender, email: `${sender.split(" ")[0]!.toLowerCase()}@example.test` }],
      receivedAt: now - hoursAgo * 3600,
      unread: true,
      flagged: false,
      preview: `About ${subject.toLowerCase()}.`,
      ...extra,
    });
    const many = (first: number, n: number, accountId: number, folder: number, subject: string, sender: string, hoursAgo: number) =>
      Array.from({ length: n }, (_, i) => row(first + i, accountId, folder, `${subject} ${i + 1}`, sender, hoursAgo + i));
    const rows: Row[] = [
      // Work: Inbox 1 (5 unread of 6), Projects 6 (2 unread, one flagged).
      row(102, 1, 1, "Q4 vendor review", "Lan Nguyen", 2),
      row(104, 1, 1, "Warehouse move timeline", "Duc Pham", 4, { unread: false }),
      ...many(111, 4, 1, 1, "Delivery dates", "Thu Ha", 5),
      row(115, 1, 6, "Pallet rental quote", "Harbor Supplies", 7),
      row(116, 1, 6, "Contract draft v2", "Bao Hoang", 8, { flagged: true }),
      // Personal: Inbox 21 (4 unread), Sent 22 (1 unread), Receipts 24 (1 flagged).
      row(103, 2, 21, "Your statement is ready", "Example Bank", 3),
      ...many(121, 3, 2, 21, "Photos from Sunday", "Mai Vo", 9),
      row(124, 2, 22, "Re: Dinner", "Minh Tran", 10),
      row(105, 2, 24, "Contract draft v3", "Bao Hoang", 30, { flagged: true, unread: false }),
      // Team Mailbox (linked, left out of the views): Inbox 31, 7 unread.
      ...many(131, 7, 3, 31, "Team request", "Sales Desk", 1),
      // Harbor Shop: Inbox 41 (3 unread), Junk 42 (6 unread).
      row(101, 4, 41, "New order 1182", "Harbor Orders", 1),
      ...many(141, 2, 4, 41, "New order", "Harbor Orders", 11),
      ...many(151, 6, 4, 42, "Prize waiting", "Spam Sender", 12),
    ];
    const folders: Record<number, [number, string, string | null][]> = {
      1: [[1, "Inbox", "inbox"], [6, "Projects", null], [7, "Archive", "archive"], [8, "Deleted Items", "trash"]],
      2: [[21, "Inbox", "inbox"], [22, "Sent", "sent"], [23, "Deleted Items", "trash"], [24, "Receipts", null]],
      3: [[31, "Inbox", "inbox"]],
      4: [[41, "Inbox", "inbox"], [42, "Junk", "junk"]],
    };
    const roleOf = (folder: number) => Object.values(folders).flat().find((f) => f[0] === folder)?.[2] ?? null;
    const inView = (view: unknown, r: Row) => {
      const role = roleOf(r.folder);
      if (view === "inboxes") return role === "inbox";
      if (view === "unread") return r.unread && !["junk", "trash", "sent", "drafts"].includes(role ?? "");
      return r.flagged && !["junk", "trash"].includes(role ?? "");
    };
    const listed = ({ folder: _folder, ...r }: Row) => r;
    const newestFirst = (a: Row, b: Row) => b.receivedAt - a.receivedAt;
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: true, contacts: true },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false },
        { id: 3, name: "Team Mailbox", username: "minh@example.test", isDefault: false, parentId: 1, ownerEmail: "team@example.test" },
        { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, calendar: false, contacts: false },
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
        // A folder's list carries no account, as the shell's does.
        offset === 0 ? rows.filter((r) => r.folder === folder).sort(newestFirst).map(({ folder: _f, accountId: _a, ...r }) => r) : [],
      listViewEmails: (view: unknown, accountIds: unknown, offset: unknown, limit: unknown) =>
        rows
          .filter((r) => (accountIds as number[]).includes(r.accountId) && inView(view, r))
          .sort(newestFirst)
          .slice(offset as number, (offset as number) + (limit as number))
          .map(listed),
      listViewConversations: (accountIds: unknown, offset: unknown, limit: unknown) =>
        rows
          .filter((r) => (accountIds as number[]).includes(r.accountId) && inView("inboxes", r))
          .sort(newestFirst)
          .slice(offset as number, (offset as number) + (limit as number))
          .map((r) => ({ ...listed(r), count: 1, unreadCount: r.unread ? 1 : 0 })),
      loadMessage: (id: unknown) => {
        const r = rows.find((x) => x.id === id);
        return {
          subject: r?.subject ?? null,
          from: r?.from ?? [],
          to: [{ name: "Minh Tran", email: "minh@example.test" }],
          cc: [],
          date: r?.receivedAt ?? null,
          text: r?.preview ?? null,
          html: null,
          blockedRemote: 0,
          remotePolicy: "block",
          attachments: [],
        };
      },
    };
  }, options.conversations ?? false);
}

const pane = (page: Page) => page.getByRole("navigation", { name: "Mailboxes" });
const unified = (page: Page) => pane(page).getByRole("list", { name: "All accounts" });
const list = (page: Page) => page.getByRole("region", { name: "Messages" });
const commands = (page: Page) => page.getByRole("toolbar", { name: "Mail commands" });

test("with one account there is no All accounts section", async ({ page }) => {
  await page.goto("/");
  await expect(pane(page).getByRole("button", { name: "Inbox" }).first()).toBeVisible();
  await expect(pane(page).getByRole("button", { name: "All accounts" })).toHaveCount(0);
});

test("All accounts lists the views with counts of the own accounts only", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await expect(unified(page).getByRole("button")).toHaveText([/All Inboxes/, /Unread/, /Flagged/]);
  // 5 + 4 + 3; the linked Team Mailbox (7) is left out.
  await expect(unified(page).getByRole("button", { name: /All Inboxes/ })).toContainText("12");
  // Every folder outside Junk, Deleted Items, Sent and Drafts: 5 + 2 + 4 + 3.
  await expect(unified(page).getByRole("button", { name: /Unread/ })).toContainText("14");
  await expect(unified(page).getByRole("button", { name: /Flagged/ })).toHaveText("Flagged");
  // Search folders has no row to show (Flagged is left out while All accounts is), so the section is hidden (D56).
  const sections = await pane(page).locator("button.section").allTextContents();
  expect(sections).toEqual(["Favourites", "All accounts"]);
});

test("All Inboxes lists every own account's Inbox with account marks", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await expect(list(page).getByRole("heading", { name: "All Inboxes" })).toBeVisible();
  await expect(list(page)).toContainText("3 accounts");
  await expect.poll(async () => (await argsOf(page, "listViewEmails")).map((a) => a.slice(0, 3))).toContainEqual(["inboxes", [1, 2, 4], 0]);
  const first = page.locator("#row-101");
  await expect(first).toHaveAttribute("title", "Harbor Shop");
  await expect(first.locator(".acct-bar")).toHaveCount(1);
  await expect(page.locator("#row-103")).toHaveAttribute("title", "Personal");
  // The view is selected, no folder is.
  await expect(unified(page).getByRole("button", { name: /All Inboxes/ })).toHaveClass(/active/);
  await expect(pane(page).locator("[data-folder].active")).toHaveCount(1);
});

test("All Inboxes lists every Inbox message of the own accounts and none of a linked one", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  // Work 6, Personal 4, Harbor Shop 3; the Team Mailbox's 7 and other folders are left out.
  const inboxRows = [102, 104, 111, 112, 113, 114, 103, 121, 122, 123, 101, 141, 142];
  for (const id of inboxRows) await expect(page.locator(`#row-${id}`)).toHaveCount(1);
  await expect(list(page).locator("button.row")).toHaveCount(inboxRows.length);
  for (const id of [131, 115, 124, 151]) await expect(page.locator(`#row-${id}`)).toHaveCount(0);
});

test("the reading pane shows the selected row's own message", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await page.locator("#row-103").click();
  await expect(page.locator("#row-103")).toHaveClass(/active/);
  await expect(page.getByRole("region", { name: "Reading pane" }).getByRole("heading", { name: "Your statement is ready" })).toBeVisible();
  await expect.poll(async () => (await argsOf(page, "loadMessage")).map((a) => a[0])).toContain(103);
});

test("opening a view closes the message of the folder open before, and back", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  const reader = page.getByRole("region", { name: "Reading pane" });
  await pane(page).getByRole("list", { name: "Work" }).getByRole("button", { name: /Inbox/ }).click();
  await page.locator("#row-104").click();
  await expect(reader.getByRole("heading", { name: "Warehouse move timeline" })).toBeVisible();
  await unified(page).getByRole("button", { name: /Unread/ }).click();
  await expect(list(page).getByRole("heading", { name: "Unread" })).toBeVisible();
  await expect(reader.getByRole("heading", { name: "Warehouse move timeline" })).toHaveCount(0);
  await expect(reader).toContainText("Select a message to read it");
  await page.locator("#row-103").click();
  await expect(reader.getByRole("heading", { name: "Your statement is ready" })).toBeVisible();
  await pane(page).getByRole("list", { name: "Work" }).getByRole("button", { name: /Projects/ }).click();
  await expect(reader.getByRole("heading", { name: "Your statement is ready" })).toHaveCount(0);
  await expect(reader).toContainText("Select a message to read it");
});

test("All Inboxes in the conversation view lists conversations; delete acts on the row's own Inbox", async ({ page }) => {
  await severalAccounts(page, { conversations: true });
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await expect.poll(async () => (await argsOf(page, "listViewConversations")).map((a) => a[0])).toContainEqual([1, 2, 4]);
  await page.locator("#row-103").click();
  await commands(page).getByRole("button", { name: "Delete" }).click();
  // Personal's Inbox (21), not the folder open before.
  await expect.poll(() => argsOf(page, "deleteConversation")).toContainEqual([103, 21]);
});

test("Unread and Flagged list messages from the store", async ({ page }) => {
  await severalAccounts(page, { conversations: true });
  await page.goto("/");
  await unified(page).getByRole("button", { name: /Unread/ }).click();
  await expect.poll(async () => (await argsOf(page, "listViewEmails")).map((a) => a.slice(0, 2))).toContainEqual(["unread", [1, 2, 4]]);
  await expect(page.locator("#row-104")).toHaveCount(0);
  // Another order reads the view again in that order.
  await list(page).getByRole("button", { name: /^By Date/ }).click();
  await page.getByRole("menuitem", { name: "From" }).click();
  await expect
    .poll(async () => (await argsOf(page, "listViewEmails")).map((a) => [a[0], a[4]]))
    .toContainEqual(["unread", { key: "from", descending: false, read: "all" }]);
  await unified(page).getByRole("button", { name: /Flagged/ }).click();
  await expect(list(page).getByRole("heading", { name: "Flagged" })).toBeVisible();
  await expect(page.locator("#row-105")).toBeVisible();
  // Unread and Flagged are message lists even with the conversation view on.
  expect(await argsOf(page, "listViewConversations")).toEqual([]);
});

test("a message of another account moves only to its own account's folders", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await page.locator("#row-103").click();
  await commands(page).getByRole("button", { name: "Move to" }).click();
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem", { name: "Receipts" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Projects" })).toHaveCount(0);
  await menu.getByRole("menuitem", { name: "Receipts" }).click();
  // Out of Personal's Inbox (21) into its Receipts (24), through the queue.
  await expect.poll(() => argsOf(page, "moveEmail")).toContainEqual([103, 21, 24]);
  // The list stays on All Inboxes.
  await expect(list(page).getByRole("heading", { name: "All Inboxes" })).toBeVisible();
});

test("a selection across accounts archives per account and cannot be moved", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await page.locator("#row-102").click();
  await page.locator("#row-103").click({ modifiers: ["Meta"] });
  const summary = page.locator(".summary");
  await expect(summary).toContainText("From 2 accounts: Work, Personal");
  await expect(summary.getByRole("button", { name: "Move to…" })).toBeDisabled();
  await expect(summary).toContainText("To move messages, select messages from one account.");
  for (const name of ["Move to", "Reply", "Reply all", "Forward", "Rules"]) {
    await expect(commands(page).getByRole("button", { name, exact: true })).toBeDisabled();
  }
  await summary.getByRole("button", { name: "Archive" }).click();
  // Work's message goes to Work's Archive; Personal has none, so its message stays.
  await expect.poll(() => argsOf(page, "moveEmail")).toContainEqual([102, 1, 7]);
  expect((await argsOf(page, "moveEmail")).some((a) => a[0] === 103)).toBe(false);
  await expect(page.getByRole("status").filter({ hasText: "1 message stayed: Personal has no Archive folder." })).toBeVisible();
});

test("flag and read work on a selection across accounts, each through the queue", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await page.locator("#row-101").click();
  await page.locator("#row-103").click({ modifiers: ["Meta"] });
  const summary = page.locator(".summary");
  await summary.getByRole("button", { name: "Flag" }).click();
  await expect.poll(async () => (await argsOf(page, "setFlagged")).map((a) => a[0]).sort()).toEqual([101, 103]);
  await summary.getByRole("button", { name: "Mark as read" }).click();
  // 101 may already be read from opening it; each id is marked on its own.
  await expect.poll(async () => [...new Set((await argsOf(page, "setRead")).filter((a) => a[1] === true).map((a) => a[0]))].sort()).toEqual([101, 103]);
});

test("reply starts on the original's account; a new message stays in the view", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await page.locator("#row-103").click();
  await commands(page).getByRole("button", { name: "Reply", exact: true }).click();
  await expect.poll(() => argsOf(page, "createReply")).toContainEqual([103, "reply"]);
  await commands(page).getByRole("button", { name: /New message/ }).first().click();
  // The default account (Work) without leaving All Inboxes.
  await expect.poll(() => argsOf(page, "createDraft")).toContainEqual([1]);
  await expect(unified(page).getByRole("button", { name: /All Inboxes/ })).toHaveClass(/active/);
});

test("choosing a folder leaves the view", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /Flagged/ }).click();
  await expect(list(page).getByRole("heading", { name: "Flagged" })).toBeVisible();
  await pane(page).getByRole("list", { name: "Work" }).getByRole("button", { name: /Projects/ }).click();
  await expect(list(page).getByRole("heading", { name: "Projects", exact: true })).toBeVisible();
  await expect(unified(page).getByRole("button", { name: /Flagged/ })).not.toHaveClass(/active/);
  expect(await calls(page)).toContain("listEmails");
});

test("All Inboxes as conversations is asked of the store in the chosen order (card ux-19)", async ({ page }) => {
  await severalAccounts(page, { conversations: true });
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await expect.poll(async () => (await argsOf(page, "listViewConversations")).length).toBeGreaterThan(0);
  await list(page).getByRole("button", { name: /^By Date/ }).click();
  await page.getByRole("menuitem", { name: "Size" }).click();
  await expect
    .poll(async () => (await argsOf(page, "listViewConversations")).at(-1)?.[4])
    .toEqual({ key: "size", descending: true });
});
