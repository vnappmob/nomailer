/**
 * Card p2-34: opening another account reads the store and syncs that
 * account alone, only when the shell says it is not current (no push stream
 * open, no sync within a minute). Start-up and Sync (F9) still sync every
 * account.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const synced = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "syncAccount").map((c) => c.args[0] as number),
  );

async function threeAccounts(page: Page) {
  await page.addInitScript(() => {
    const folder = (id: number, name: string, role: string | null) => ({ id, name, role, total: 0, unread: 0, parentId: null });
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: false, contacts: false },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false },
        { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, calendar: false, contacts: false },
      ],
      listMailboxes: (accountId: unknown) =>
        ({
          1: [folder(1, "Inbox", "inbox")],
          2: [folder(21, "Inbox", "inbox")],
          4: [folder(41, "Inbox", "inbox")],
        })[accountId as number] ?? [],
      listEmails: [],
      listConversations: [],
    };
  });
}

const folderButton = (page: Page, id: number) => page.locator(`#pane-folders ul.account-folders [data-folder="${id}"]`);

async function openFolder(page: Page, id: number) {
  await folderButton(page, id).click();
  await expect(folderButton(page, id)).toHaveClass(/\bactive\b/);
}

test("switching between three current accounts syncs none of them", async ({ page }) => {
  await threeAccounts(page);
  await page.goto("/");
  // Start-up brings every account up to date.
  await expect.poll(() => synced(page)).toEqual([1, 2, 4]);
  for (const id of [21, 41, 1, 21, 41, 1]) await openFolder(page, id);
  await page.waitForTimeout(200);
  expect(await synced(page)).toEqual([1, 2, 4]);
});

test("an account that is not current is synced alone when opened", async ({ page }) => {
  await threeAccounts(page);
  await page.goto("/");
  await expect.poll(() => synced(page)).toEqual([1, 2, 4]);
  await page.evaluate(() => {
    window.__nomailerStubOverrides = { ...window.__nomailerStubOverrides, syncDue: (id: unknown) => id === 2 };
  });
  await openFolder(page, 21);
  await expect.poll(() => synced(page)).toEqual([1, 2, 4, 2]);
  await openFolder(page, 41);
  await openFolder(page, 1);
  await page.waitForTimeout(200);
  expect(await synced(page)).toEqual([1, 2, 4, 2]);
});

test("Sync (F9) still syncs every account", async ({ page }) => {
  await threeAccounts(page);
  await page.goto("/");
  await expect.poll(() => synced(page)).toEqual([1, 2, 4]);
  await openFolder(page, 41);
  await page.keyboard.press("F9");
  await expect.poll(() => synced(page)).toEqual([1, 2, 4, 1, 2, 4]);
});

test("an account opened while a sync runs is checked once that sync ends", async ({ page }) => {
  await threeAccounts(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      syncAccount: () => new Promise((resolve) => setTimeout(() => resolve({ full: false, stored: 0, removed: 0 }), 400)),
      syncDue: (id: unknown) => id === 4,
    };
  });
  await page.goto("/");
  // Opened during the start-up sync, which is still on its first account.
  await openFolder(page, 41);
  await expect.poll(() => synced(page), { timeout: 5000 }).toEqual([1, 2, 4, 4]);
});
