/**
 * Card ux-42, slice 5 of D50 (D56): Favourites and Search folders across
 * accounts, and under the rail filter ("Slice 5" in docs/02-architecture.md).
 * The stub has Work (with a linked Team Mailbox), Personal and Harbor Shop.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** `count` own accounts (3 by default: Work with a linked Team Mailbox, Personal, Harbor Shop). */
async function accounts(page: Page, count = 3) {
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
    const list =
      count === 3
        ? [
            { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: true, contacts: true },
            { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false },
            { id: 3, name: "Team Mailbox", username: "minh@example.test", isDefault: false, parentId: 1, ownerEmail: "team@example.test" },
            { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, calendar: true, contacts: false },
          ]
        : Array.from({ length: count }, (_, i) => ({
            id: i + 1,
            name: `Account ${i + 1}`,
            username: `user${i + 1}@example.test`,
            isDefault: i === 0,
            calendar: false,
            contacts: false,
          }));
    const boxes: Record<number, unknown[]> =
      count === 3
        ? {
            1: [folder(1, "Inbox", "inbox", 5), folder(6, "Projects", null)],
            2: [folder(21, "Inbox", "inbox", 4), folder(22, "Sent", "sent")],
            3: [folder(31, "Inbox", "inbox", 7)],
            4: [folder(41, "Inbox", "inbox", 3)],
          }
        : Object.fromEntries(list.map((a) => [a.id, [folder(a.id * 100, "Inbox", "inbox", a.id)]]));
    window.__nomailerStubOverrides = {
      listAccounts: list,
      listMailboxes: (accountId: unknown) => boxes[accountId as number] ?? [],
      "calendar.listCalendars": [],
      "calendar.listOccurrences": [],
      listAddressBooks: [],
      directoryList: { state: "none", entries: [] },
      listContacts: [],
    };
  }, count);
}


const rail = (page: Page) => page.getByRole("navigation", { name: "Modules" });
const pane = (page: Page) => page.locator("#pane-folders");
const favourites = (page: Page) => pane(page).getByRole("list", { name: "Favourites" });
const searches = (page: Page) => pane(page).getByRole("list", { name: "Search folders" });
const stored = (page: Page) => page.evaluate(() => JSON.parse(localStorage.getItem("favourites.v2") ?? "null"));

async function pin(page: Page, folder: number) {
  await pane(page).locator(`[data-folder="${folder}"]`).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Add to Favourites" }).click();
}

test("a folder of any account is added to the one list, marked with its account", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await pin(page, 21);
  await pin(page, 6);
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(2);
  expect(await stored(page)).toEqual([
    { account: 2, folder: 21 },
    { account: 1, folder: 6 },
  ]);
  const first = favourites(page).locator('[data-folder="21"]');
  await expect(first).toContainText("Inbox");
  await expect(first.locator("[data-of-account]")).toHaveText("Personal");
  await expect(first).toHaveAttribute("title", /Personal/);
  await page.screenshot({ path: "test-results/ux-42-favourites.png" });
  // The row opens its folder in its account, and the menu offers Remove.
  await first.click();
  await expect(first).toHaveClass(/active/);
  await first.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Remove from Favourites" }).click();
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(1);
  expect(await stored(page)).toEqual([{ account: 1, folder: 6 }]);
});

test("the old per-account lists are joined once in account order", async ({ page }) => {
  await accounts(page);
  await page.addInitScript(() => {
    if (localStorage.getItem("favourites.v2") === null) {
      localStorage.setItem("favourites:2", "[21]");
      localStorage.setItem("favourites:1", "[6,1]");
    }
  });
  await page.goto("/");
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(3);
  expect(await stored(page)).toEqual([
    { account: 1, folder: 6 },
    { account: 1, folder: 1 },
    { account: 2, folder: 21 },
  ]);
  expect(await page.evaluate(() => [localStorage.getItem("favourites:1"), localStorage.getItem("favourites:2")])).toEqual([null, null]);
});

test("entries of removed accounts and of missing folders drop out", async ({ page }) => {
  await accounts(page);
  await page.addInitScript(() => {
    if (localStorage.getItem("favourites.v2") === null)
      localStorage.setItem("favourites.v2", JSON.stringify([{ account: 99, folder: 5 }, { account: 1, folder: 777 }, { account: 2, folder: 22 }]));
  });
  await page.goto("/");
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(1);
  await expect(favourites(page).locator('[data-folder="22"]')).toBeVisible();
  // The removed account's entry is deleted; the missing folder of a live account waits for the folder lists.
  await expect.poll(() => stored(page)).toEqual([{ account: 1, folder: 777 }, { account: 2, folder: 22 }]);
});

test("a unified view can be pinned from its context menu", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await pane(page).locator('[data-view="unread"]').first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Add to Favourites" }).click();
  await expect(favourites(page).locator('[data-view="unread"]')).toBeVisible();
  await expect(favourites(page).locator("[data-of-account]")).toHaveCount(0);
  expect(await stored(page)).toEqual([{ view: "unread" }]);
  await favourites(page).locator('[data-view="unread"]').click();
  await expect(favourites(page).locator('[data-view="unread"]')).toHaveClass(/active/);
});

test("under the rail filter only the filtered account's entries show, views hidden", async ({ page }) => {
  await accounts(page);
  await page.addInitScript(() => {
    if (localStorage.getItem("favourites.v2") === null)
      localStorage.setItem(
        "favourites.v2",
        JSON.stringify([{ account: 2, folder: 21 }, { view: "inboxes" }, { account: 1, folder: 6 }, { account: 3, folder: 31 }, { account: 4, folder: 41 }]),
      );
  });
  await page.goto("/");
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(5);
  // Work, with its linked Team Mailbox.
  await rail(page).getByRole("group", { name: "Accounts" }).getByRole("button").first().click();
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(2);
  await expect(favourites(page).locator('[data-folder="6"]')).toBeVisible();
  await expect(favourites(page).locator('[data-folder="31"]')).toBeVisible();
  await expect(favourites(page).locator("[data-view]")).toHaveCount(0);
  await page.screenshot({ path: "test-results/ux-42-filtered.png" });
  // Personal.
  await rail(page).getByRole("group", { name: "Accounts" }).getByRole("button").nth(1).click();
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(1);
  await expect(favourites(page).locator('[data-folder="21"]')).toBeVisible();
  // Mail again shows every entry.
  await rail(page).getByRole("button", { name: /Mail$/ }).click();
  await expect(favourites(page).locator("[data-folder]")).toHaveCount(5);
});

test("Search folders is hidden while it has no row", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await expect(pane(page).locator("button.section", { hasText: "All accounts" })).toBeVisible();
  await expect(pane(page).locator("button.section", { hasText: "Search folders" })).toHaveCount(0);
  // Under a filter the account's own Flagged brings it back.
  await rail(page).getByRole("group", { name: "Accounts" }).getByRole("button").first().click();
  await expect(pane(page).locator("button.section", { hasText: "Search folders" })).toHaveCount(1);
});

test("Search folders list every account's searches; one of another account runs there", async ({ page }) => {
  await accounts(page);
  await page.addInitScript(() => {
    localStorage.setItem(
      "savedSearches:2",
      JSON.stringify([{ id: "s-p", name: "Receipts", text: "receipt", filters: {}, date: "any" }]),
    );
  });
  await page.goto("/");
  // With the All accounts section the built-in Flagged is left out.
  await expect(searches(page).locator("[data-search]")).toHaveCount(1);
  const row = searches(page).locator('[data-search="s-p"]');
  await expect(row.locator("[data-of-account]")).toHaveText("Personal");
  await row.click();
  await expect(row).toHaveClass(/active/);
  const ran = await argsOf(page, "searchLocal");
  expect(ran.some((a) => a[0] === 2 && a[1] === "receipt")).toBe(true);
  // Under a filter on Work: no search of Personal; the Flagged of Work and of its linked Team Mailbox is back.
  await rail(page).getByRole("group", { name: "Accounts" }).getByRole("button").first().click();
  await expect(searches(page).locator('[data-search="s-p"]')).toHaveCount(0);
  await expect(searches(page).locator('[data-search="flagged"]')).toHaveCount(2);
  await page.screenshot({ path: "test-results/ux-42-search-folders.png" });
});
