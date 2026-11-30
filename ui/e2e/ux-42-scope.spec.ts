/**
 * Card ux-42, slice 6 of D50 (D68): the search scope. Current folder, This
 * account and All accounts as Outlook users know them, the default by what
 * is selected, results from several accounts with their account marks, and
 * the choices under the rail filter, in unified views and in the web client
 * ("Slice 6: Search scope" in docs/02-architecture.md). The stub has the
 * accounts of ux-38-unified.spec.ts: Work, Personal, the linked Team Mailbox
 * under Work and Harbor Shop; it searches subjects.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function severalAccounts(page: Page, options: { conversations?: boolean; failServer?: number[] } = {}) {
  await page.addInitScript(([conversations, failServer]) => {
    (window as unknown as { __failServer?: number[] }).__failServer = failServer as number[];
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
    const match = (accountId: number, folder: number | null, text: unknown) =>
      rows
        .filter((r) => r.accountId === accountId && (folder === null || r.folder === folder))
        .filter((r) => r.subject.toLowerCase().includes(String(text).toLowerCase()))
        .sort(newestFirst);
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
      searchLocal: (accountId: unknown, text: unknown, filters: unknown) => match(accountId as number, (filters as { mailboxId?: number | null } | undefined)?.mailboxId ?? null, text).map(({ folder: _f, accountId: _a, ...r }) => r),
      searchLocalIn: (targets: unknown, text: unknown) =>
        (targets as { accountId: number; mailboxId: number | null }[])
          .flatMap((t) => match(t.accountId, t.mailboxId, text))
          .sort(newestFirst)
          .map(listed),
      searchServer: (accountId: unknown) => {
        if ((window as unknown as { __failServer?: number[] }).__failServer?.includes(accountId as number)) {
          throw { kind: "network", message: "The server could not be reached." };
        }
        return [];
      },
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
  }, [options.conversations ?? false, options.failServer ?? []] as const);
}

const pane = (page: Page) => page.getByRole("navigation", { name: "Mailboxes" });
const unified = (page: Page) => pane(page).getByRole("list", { name: "All accounts" });
const list = (page: Page) => page.getByRole("region", { name: "Messages" });
const scope = (page: Page) => page.getByRole("radiogroup", { name: "Search in" });
const searchBox = (page: Page) => page.getByRole("searchbox", { name: /Search mail/ });
const folderChip = (page: Page) => page.getByRole("group", { name: "Search filters" }).locator("span[aria-hidden]", { hasText: /^Folder:/ });
const folderOf = (page: Page, account: string, name: RegExp) => pane(page).getByRole("list", { name: account }).getByRole("button", { name });

test("a folder searches This account by default and offers all three scopes", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await folderOf(page, "Work", /Projects/).click();
  await searchBox(page).fill("contract");
  await expect(scope(page).getByRole("radio")).toHaveText(["Current folder", "This account", "All accounts"]);
  await expect(scope(page).getByRole("radio", { name: "This account" })).toHaveAttribute("aria-checked", "true");
  await expect(page.locator("#row-116")).toHaveCount(1);
  await expect(page.locator("#row-105")).toHaveCount(0);
  await expect(list(page)).toContainText("in all folders");
  await expect(folderChip(page)).toHaveText("Folder: All folders");
  await expect.poll(async () => (await argsOf(page, "searchLocal")).at(-1)?.slice(0, 2)).toEqual([1, "contract"]);
  // No account marks with one account's results.
  await expect(page.locator("#row-116")).not.toHaveAttribute("title", "Work");
});

test("All accounts merges every own account's results with their account", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await folderOf(page, "Work", /Projects/).click();
  await searchBox(page).fill("contract");
  await expect(page.locator("#row-116")).toHaveCount(1);
  await scope(page).getByRole("radio", { name: "All accounts" }).click();
  await expect.poll(async () => (await argsOf(page, "searchLocalIn")).at(-1)?.slice(0, 2)).toEqual([
    [
      { accountId: 1, mailboxId: null },
      { accountId: 2, mailboxId: null },
      { accountId: 4, mailboxId: null },
    ],
    "contract",
  ]);
  await expect(list(page).locator("button.row")).toHaveCount(2);
  await expect(page.locator("#row-116")).toHaveAttribute("title", "Work");
  await expect(page.locator("#row-105")).toHaveAttribute("title", "Personal");
  await expect(page.locator("#row-105 .acct-bar")).toHaveCount(1);
  await expect(list(page).locator("[data-search-accounts]")).toHaveText("3 accounts");
  await expect(list(page)).toContainText("in all accounts");
  // The Folder filter belongs to one account; it is hidden.
  await expect(folderChip(page)).toHaveCount(0);
  // Each account's server is asked once; the linked Team Mailbox is not searched.
  await expect.poll(async () => (await argsOf(page, "searchServer")).map((a) => a[0]).slice(-3).sort()).toEqual([1, 2, 4]);
});

test("a row of another account acts on its account, and Clear goes back to the folder", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await folderOf(page, "Work", /Projects/).click();
  await searchBox(page).fill("contract");
  await scope(page).getByRole("radio", { name: "All accounts" }).click();
  await page.locator("#row-105").click();
  await expect(page.getByRole("region", { name: "Reading pane" }).getByRole("heading", { name: "Contract draft v3" })).toBeVisible();
  // Commands act on the row's account: Personal has no Archive folder, Work has.
  const archive = page.getByRole("toolbar", { name: "Mail commands" }).getByRole("button", { name: "Archive" });
  await expect(archive).toBeDisabled();
  await page.locator("#row-116").click();
  await expect(archive).toBeEnabled();
  await page.locator("#row-105").click();
  await expect(archive).toBeDisabled();
  await list(page).getByRole("button", { name: "Clear", exact: true }).click();
  await expect(list(page).getByRole("heading", { name: "Projects" })).toBeVisible();
  await expect(page.locator("#row-115")).toHaveCount(1);
  await expect(page.locator("#row-116")).toHaveCount(1);
});

test("Current folder searches the folder shown", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await folderOf(page, "Work", /Projects/).click();
  await searchBox(page).fill("contract");
  await scope(page).getByRole("radio", { name: "Current folder" }).click();
  await expect.poll(async () => (await argsOf(page, "searchLocal")).at(-1)).toEqual([1, "contract", { mailboxId: 6 }]);
  await expect(list(page)).toContainText("in Projects");
  await expect(folderChip(page)).toHaveCount(0);
  await searchBox(page).fill("delivery");
  await expect(list(page).locator("button.row")).toHaveCount(0);
  await expect(scope(page).getByRole("radio", { name: "Current folder" })).toHaveAttribute("aria-checked", "true");
});

test("All Inboxes searches All accounts, or every Inbox with Current folder", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /All Inboxes/ }).click();
  await searchBox(page).fill("contract");
  await expect(scope(page).getByRole("radio")).toHaveText(["Current folder", "All accounts"]);
  await expect(scope(page).getByRole("radio", { name: "All accounts" })).toHaveAttribute("aria-checked", "true");
  await expect(list(page).locator("button.row")).toHaveCount(2);
  await scope(page).getByRole("radio", { name: "Current folder" }).click();
  await expect.poll(async () => (await argsOf(page, "searchLocalIn")).at(-1)?.[0]).toEqual([
    { accountId: 1, mailboxId: 1 },
    { accountId: 2, mailboxId: 21 },
    { accountId: 4, mailboxId: 41 },
  ]);
  await expect(list(page).locator("button.row")).toHaveCount(0);
  await expect(list(page)).toContainText("in All Inboxes");
  // Not saved from here: the scope cannot be kept by a search of one account.
  await expect(page.getByRole("button", { name: "Save search" })).toHaveCount(0);
  // Clear goes back to the view.
  await list(page).getByRole("button", { name: "Clear", exact: true }).click();
  await expect(list(page).getByRole("heading", { name: "All Inboxes" })).toBeVisible();
});

test("Unread and Flagged search every account without a control", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await unified(page).getByRole("button", { name: /Flagged/ }).click();
  await searchBox(page).fill("contract");
  await expect(list(page).locator("button.row")).toHaveCount(2);
  await expect(scope(page)).toHaveCount(0);
  await expect(page.locator("#row-116")).toHaveAttribute("title", "Work");
});

test("under the rail filter All accounts is not offered", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await page.getByRole("navigation", { name: "Modules" }).getByRole("group", { name: "Accounts" }).getByRole("button").nth(1).click();
  await expect(pane(page).getByRole("list", { name: "All accounts" })).toHaveCount(0);
  await searchBox(page).fill("contract");
  await expect(scope(page).getByRole("radio")).toHaveText(["Current folder", "This account"]);
  await expect(page.locator("#row-105")).toHaveCount(1);
  await expect(page.locator("#row-116")).toHaveCount(0);
});

test("an account whose server cannot be searched is named, the others' results stay", async ({ page }) => {
  await severalAccounts(page, { failServer: [4] });
  await page.goto("/");
  await folderOf(page, "Work", /Inbox/).click();
  await searchBox(page).fill("contract");
  await scope(page).getByRole("radio", { name: "All accounts" }).click();
  await expect(list(page)).toContainText("Showing messages on this computer only for Harbor Shop; its server could not be searched.");
  await expect(list(page).locator("button.row")).toHaveCount(2);
});

test("a search saved with All accounts runs on every account again", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await folderOf(page, "Work", /Inbox/).click();
  await searchBox(page).fill("contract");
  await scope(page).getByRole("radio", { name: "All accounts" }).click();
  await expect(list(page).locator("button.row")).toHaveCount(2);
  await page.getByRole("button", { name: "Save search" }).click();
  const dialog = page.getByRole("dialog", { name: "Save search" });
  await dialog.getByLabel("Name").fill("Contracts");
  await dialog.getByRole("button", { name: "Save" }).click();
  const saved = await page.evaluate(() => JSON.parse(localStorage.getItem("savedSearches:1") ?? "[]"));
  expect(saved[0]).toMatchObject({ name: "Contracts", text: "contract", scope: "all" });
  await list(page).getByRole("button", { name: "Clear", exact: true }).click();
  await expect(list(page).getByRole("heading", { name: "Inbox" })).toBeVisible();
  await pane(page).getByRole("list", { name: "Search folders" }).getByRole("button", { name: /Contracts/ }).click();
  await expect(scope(page).getByRole("radio", { name: "All accounts" })).toHaveAttribute("aria-checked", "true");
  await expect(list(page).locator("button.row")).toHaveCount(2);
});

test("with one account there is no All accounts scope", async ({ page }) => {
  await page.goto("/");
  await pane(page).getByRole("button", { name: /Inbox/ }).first().click();
  await searchBox(page).fill("budget");
  await expect(scope(page).getByRole("radio")).toHaveText(["Current folder", "This account"]);
});

test("the web client offers Current folder and This account only", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubProps = { unifiedViews: false };
  });
  await severalAccounts(page);
  await page.goto("/");
  await folderOf(page, "Work", /Inbox/).click();
  await searchBox(page).fill("contract");
  await expect(scope(page).getByRole("radio")).toHaveText(["Current folder", "This account"]);
});
