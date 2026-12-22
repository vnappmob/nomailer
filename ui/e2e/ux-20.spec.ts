/**
 * Card ux-20 (D57): the read-state filter of the message list: a Filter
 * button in the list header with All, Unread and Read; the choice goes to
 * the store's query, resets when another folder is opened, keeps the rows the
 * user read in place until the list is left (card ux-132, D114), and is hidden in
 * the Unread view ("Read-state filter of the message list" in
 * docs/02-architecture.md). The same menu also has Flagged, To me and Has
 * attachments. The stub holds six messages in the Inbox and answers the
 * filter as the store does: 100 and 104 are addressed to the account, 102
 * and 103 have a file, and 100 and 101 are flagged with `flagged: true`.
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function setUp(page: Page, options: { conversations?: boolean; allRead?: boolean; twoAccounts?: boolean; flagged?: boolean; nothing?: boolean } = {}) {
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
      flagged: !!o.flagged && i < 2,
      hasAttachment: i === 2 || i === 3,
      preview: `Preview ${i}`,
      ...(o.conversations ? { count: 2, unreadCount: i % 2 === 0 ? 1 : 0 } : {}),
    }));
    const keep = (read: unknown, held: number[] = []) =>
      rows.filter((r) => {
        switch (read) {
          case "unread":
            return r.unread || held.includes(r.id);
          case "read":
            return !r.unread || held.includes(r.id);
          case "flagged":
            return r.flagged;
          case "toMe":
            return !o.nothing && (r.id === 100 || r.id === 104);
          case "attachments":
            return !o.nothing && r.hasAttachment;
          default:
            return true;
        }
      });
    const overrides: Record<string, unknown> = {
      listEmails: (box: unknown, offset: unknown, _limit: unknown, sort: { read?: string; held?: number[] } | null) =>
        Number(box) === 1 && offset === 0 ? keep(sort?.read, sort?.held) : [],
      listConversations: (box: unknown, offset: unknown, _limit: unknown, read: unknown, sort: { held?: number[] } | null) =>
        Number(box) === 1 && offset === 0 ? keep(read, sort?.held) : [],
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

async function choose(page: Page, name: "All" | "Unread" | "Read" | "Flagged" | "To me" | "Has attachments") {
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
  await expect(page.getByRole("menuitemradio")).toHaveText([/All/, /Unread/, /Read/, /Flagged/, /To me/, /Has attachments/]);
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

test("a message read while Unread is on stays when the selection moves away", async ({ page }) => {
  await setUp(page);
  await choose(page, "Unread");
  await expect(rows(page)).toHaveCount(3);
  await rows(page).nth(0).click();
  await expect(page.getByText("Body of 100")).toBeVisible();
  // Marked read by opening it, yet still listed, and no longer unread.
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).nth(0)).toContainText("Subject 0");
  await expect(rows(page).nth(0)).not.toHaveClass(/unread/);
  // Opening another message leaves the first in place (card ux-132, D114).
  await rows(page).nth(1).click();
  await expect(page.getByText("Body of 102")).toBeVisible();
  await expect(rows(page).nth(1)).not.toHaveClass(/unread/);
  await expect(list(page).getByText("Subject 0")).toBeVisible();
  await expect(rows(page)).toHaveCount(3);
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

test("Flagged, To me and Has attachments each ask the store and show what it returns", async ({ page }) => {
  await setUp(page, { flagged: true });
  await expect(rows(page)).toHaveCount(6);

  await choose(page, "Flagged");
  await expect(rows(page)).toHaveCount(2);
  await expect(filter(page)).toHaveText("Flagged");
  await expect(filter(page)).toHaveAccessibleName("Filter: flagged");
  let asked = await argsOf(page, "listEmails");
  expect((asked[asked.length - 1]![3] as { read: string }).read).toBe("flagged");

  await choose(page, "To me");
  await expect(rows(page)).toHaveCount(2);
  await expect(list(page).getByText("Subject 0")).toBeVisible();
  await expect(list(page).getByText("Subject 4")).toBeVisible();
  await expect(filter(page)).toHaveText("To me");
  await expect(filter(page)).toHaveAccessibleName("Filter: to me");
  asked = await argsOf(page, "listEmails");
  expect((asked[asked.length - 1]![3] as { read: string }).read).toBe("toMe");

  await choose(page, "Has attachments");
  await expect(rows(page)).toHaveCount(2);
  await expect(list(page).getByText("Subject 2")).toBeVisible();
  await expect(filter(page)).toHaveText("Has attachments");
  asked = await argsOf(page, "listEmails");
  expect((asked[asked.length - 1]![3] as { read: string }).read).toBe("attachments");

  await choose(page, "All");
  await expect(rows(page)).toHaveCount(6);
});

test("the new filters have their own empty states and reset with the folder", async ({ page }) => {
  await setUp(page);
  await expect(rows(page)).toHaveCount(6);
  await choose(page, "Flagged");
  await expect(list(page).getByRole("heading", { name: "No flagged messages" })).toBeVisible();
  await expect(list(page).getByText("Messages you flag will appear here.")).toBeVisible();
  await list(page).getByRole("button", { name: "Show all" }).click();
  await expect(rows(page)).toHaveCount(6);

  await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /Sent/ }).click();
  await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /Inbox/ }).click();
  await expect(filter(page)).toHaveText("Filter");
  await choose(page, "Has attachments");
  await expect(rows(page)).toHaveCount(2);
  await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /Sent/ }).click();
  await expect(filter(page)).toHaveText("Filter");
});

test("To me and Has attachments give their empty text when nothing matches", async ({ page }) => {
  await setUp(page, { nothing: true });
  await choose(page, "To me");
  await expect(list(page).getByRole("heading", { name: "No messages to you" })).toBeVisible();
  await expect(list(page).getByText("Messages with your address in To or Cc will appear here.")).toBeVisible();
  await choose(page, "Has attachments");
  await expect(list(page).getByRole("heading", { name: "No messages with attachments" })).toBeVisible();
  await expect(list(page).getByText("Messages with files attached will appear here.")).toBeVisible();
});

test("conversations ask the store for each new filter", async ({ page }) => {
  await setUp(page, { conversations: true, flagged: true });
  await expect(rows(page)).toHaveCount(6);
  for (const [name, value, count] of [
    ["Flagged", "flagged", 2],
    ["To me", "toMe", 2],
    ["Has attachments", "attachments", 2],
  ] as const) {
    await choose(page, name);
    await expect(rows(page)).toHaveCount(count);
    const asked = await argsOf(page, "listConversations");
    expect(asked[asked.length - 1]![3]).toBe(value);
  }
});

test("a message read under To me stays listed and nothing is held", async ({ page }) => {
  await setUp(page);
  await choose(page, "To me");
  await expect(rows(page)).toHaveCount(2);
  await rows(page).nth(0).click();
  await expect(page.getByText("Body of 100")).toBeVisible();
  await rows(page).nth(1).click();
  await expect(page.getByText("Body of 104")).toBeVisible();
  await expect(rows(page)).toHaveCount(2);
});
