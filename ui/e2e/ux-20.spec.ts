/**
 * Card ux-20 (D57): the read-state filter of the message list: a Filter
 * button in the list header with All, Unread and Read; the choice goes to
 * the store's query, resets when another folder is opened, keeps a row the
 * user just read in place until the selection moves away, and is hidden in
 * the Unread view ("Read-state filter of the message list" in
 * docs/02-architecture.md). The stub holds six messages in the Inbox and
 * answers the filter as the store does.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function setUp(page: Page, options: { conversations?: boolean; allRead?: boolean; twoAccounts?: boolean } = {}) {
  await page.addInitScript((o) => {
    localStorage.setItem("groupByConversation", o.conversations ? "true" : "false");
    const now = Math.floor(Date.now() / 1000);
    const rows = Array.from({ length: 6 }, (_, i) => ({
      id: 100 + i,
      subject: `Subject ${i}`,
      from: [{ name: `Sender ${i}`, email: `sender${i}@example.test` }],
      receivedAt: now - i * 3600,
      // 100, 102 and 104 are unread.
      unread: o.allRead ? false : i % 2 === 0,
      flagged: false,
      preview: `Preview ${i}`,
      ...(o.conversations ? { count: 2, unreadCount: i % 2 === 0 ? 1 : 0 } : {}),
    }));
    const keep = (read: unknown) => rows.filter((r) => read === "unread" ? r.unread : read === "read" ? !r.unread : true);
    const overrides: Record<string, unknown> = {
      listEmails: (box: unknown, offset: unknown, _limit: unknown, sort: { read?: string } | null) =>
        Number(box) === 1 && offset === 0 ? keep(sort?.read) : [],
      listConversations: (box: unknown, offset: unknown, _limit: unknown, read: unknown) =>
        Number(box) === 1 && offset === 0 ? keep(read) : [],
      setRead: (id: unknown, read: unknown) => {
        const r = rows.find((x) => x.id === Number(id));
        if (r) {
          r.unread = !read;
          if (r.unreadCount !== undefined) r.unreadCount = read ? 0 : 1;
        }
        return undefined;
      },
      listConversation: (id: unknown) => rows.filter((r) => r.id === Number(id)),
      loadMessage: (id: unknown) => {
        const r = rows.find((x) => x.id === Number(id)) ?? rows[0]!;
        return {
          subject: r.subject,
          from: r.from,
          to: [{ name: "Pilot", email: "pilot@example.test" }],
          cc: [],
          date: r.receivedAt,
          text: `Body of ${r.id}`,
          html: null,
          blockedRemote: 0,
          remotePolicy: "ask",
          attachments: [],
        };
      },
    };
    if (o.twoAccounts) {
      overrides.listAccounts = [
        { id: 1, name: "Work", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
        { id: 2, name: "Personal", username: "pilot@home.example.test", isDefault: false, calendar: false, contacts: false },
      ];
      overrides.listViewEmails = (view: unknown, _a: unknown, offset: unknown, _l: unknown, sort: { read?: string } | null) =>
        offset === 0 ? keep(view === "unread" ? "unread" : sort?.read) : [];
    }
    window.__nomailerStubOverrides = overrides;
  }, options);
  await page.goto("/");
}

const list = (page: Page) => page.getByRole("region", { name: "Messages" });
const rows = (page: Page) => list(page).locator("button.row");
const filter = (page: Page) => list(page).getByRole("button", { name: /^Filter/ });

async function choose(page: Page, name: "All" | "Unread" | "Read") {
  await filter(page).click();
  await page.getByRole("menuitemradio", { name, exact: true }).click();
}

test("the filter asks the store and shows only what it returns", async ({ page }) => {
  await setUp(page);
  await expect(rows(page)).toHaveCount(6);
  await expect(filter(page)).toHaveText("Filter");
  await expect(filter(page)).toHaveAccessibleName("Filter: all messages");

  await filter(page).click();
  await expect(page.getByRole("menu", { name: "Filter messages" })).toBeVisible();
  await expect(page.getByRole("menuitemradio")).toHaveText([/All/, /Unread/, /Read/]);
  await expect(page.getByRole("menuitemradio", { name: "All" })).toHaveAttribute("aria-checked", "true");
  await page.getByRole("menuitemradio", { name: "Unread" }).click();

  await expect(rows(page)).toHaveCount(3);
  await expect(filter(page)).toHaveText("Unread");
  await expect(filter(page)).toHaveAccessibleName("Filter: unread");
  const asked = await argsOf(page, "listEmails");
  expect((asked[asked.length - 1]![3] as { read: string }).read).toBe("unread");

  await choose(page, "Read");
  await expect(rows(page)).toHaveCount(3);
  await expect(list(page).getByText("Subject 1")).toBeVisible();
  await choose(page, "All");
  await expect(rows(page)).toHaveCount(6);
  await expect(filter(page)).toHaveText("Filter");
});

test("it works from the keyboard", async ({ page }) => {
  await setUp(page);
  await expect(rows(page)).toHaveCount(6);
  await filter(page).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menu", { name: "Filter messages" })).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(rows(page)).toHaveCount(3);
  await expect(filter(page)).toHaveText("Unread");
});

test("a message read while Unread is on stays until the selection moves away", async ({ page }) => {
  await setUp(page);
  await choose(page, "Unread");
  await expect(rows(page)).toHaveCount(3);
  await rows(page).nth(0).click();
  await expect(page.getByText("Body of 100")).toBeVisible();
  // Marked read by opening it, yet still listed, and no longer unread.
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).nth(0)).toContainText("Subject 0");
  await expect(rows(page).nth(0)).not.toHaveClass(/unread/);
  // Opening another message lets the first go.
  await rows(page).nth(1).click();
  await expect(page.getByText("Body of 102")).toBeVisible();
  await expect(list(page).getByText("Subject 0")).toHaveCount(0);
  await expect(rows(page)).toHaveCount(2);
});

test("it resets to All when another folder is opened", async ({ page }) => {
  await setUp(page);
  await choose(page, "Unread");
  await expect(rows(page)).toHaveCount(3);
  await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /Sent/ }).click();
  await expect(filter(page)).toHaveText("Filter");
  await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /Inbox/ }).click();
  await expect(rows(page)).toHaveCount(6);
});

test("an empty result says so and offers Show all", async ({ page }) => {
  await setUp(page, { allRead: true });
  await expect(rows(page)).toHaveCount(6);
  await choose(page, "Unread");
  await expect(list(page).getByRole("heading", { name: "No unread messages" })).toBeVisible();
  await expect(list(page).getByText("Messages you have not read will appear here.")).toBeVisible();
  await list(page).getByRole("button", { name: "Show all" }).click();
  await expect(rows(page)).toHaveCount(6);
});

test("conversations are filtered by any unread message and asked of the store", async ({ page }) => {
  await setUp(page, { conversations: true });
  await expect(rows(page)).toHaveCount(6);
  await choose(page, "Unread");
  await expect(rows(page)).toHaveCount(3);
  const asked = await argsOf(page, "listConversations");
  expect(asked[asked.length - 1]![3]).toBe("unread");
});

test("the Unread view has no filter", async ({ page }) => {
  await setUp(page, { twoAccounts: true });
  await expect(rows(page)).toHaveCount(6);
  await expect(filter(page)).toBeVisible();
  await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("list", { name: "All accounts" }).getByRole("button", { name: /Unread/ }).click();
  await expect(list(page).getByRole("heading", { name: "Unread" })).toBeVisible();
  await expect(filter(page)).toHaveCount(0);
});
