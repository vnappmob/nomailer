/**
 * Card p2-35: Sync (F9) and start-up ask the shell for every side step of
 * a sync, opening an account does not; the outbox poll stops while the
 * window is hidden and reads at once when it shows again.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const recorded = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function twoAccounts(page: Page) {
  await page.addInitScript(() => {
    const folder = (id: number, name: string, role: string | null) => ({ id, name, role, total: 0, unread: 0, parentId: null });
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: false, contacts: false },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false },
      ],
      listMailboxes: (accountId: unknown) =>
        ({ 1: [folder(1, "Inbox", "inbox")], 2: [folder(21, "Inbox", "inbox")] })[accountId as number] ?? [],
      listEmails: [],
      listConversations: [],
    };
  });
}

async function setHidden(page: Page, hidden: boolean) {
  await page.evaluate((h) => {
    Object.defineProperty(document, "hidden", { configurable: true, get: () => h });
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => (h ? "hidden" : "visible") });
    document.dispatchEvent(new Event("visibilitychange"));
  }, hidden);
}

test("start-up and F9 ask for every side step; opening an account does not", async ({ page }) => {
  await twoAccounts(page);
  await page.goto("/");
  await expect.poll(async () => (await recorded(page, "syncAccount")).length).toBe(2);
  expect(await recorded(page, "syncAccount")).toEqual([
    [1, { all: true }],
    [2, { all: true }],
  ]);
  await page.evaluate(() => {
    window.__nomailerStubOverrides = { ...window.__nomailerStubOverrides, syncDue: () => true };
  });
  await page.locator('#pane-folders ul.account-folders [data-folder="21"]').click();
  await expect.poll(async () => (await recorded(page, "syncAccount")).length).toBe(3);
  expect((await recorded(page, "syncAccount"))[2]).toEqual([2, { all: false }]);
  await page.keyboard.press("F9");
  await expect.poll(async () => (await recorded(page, "syncAccount")).length).toBe(5);
  expect((await recorded(page, "syncAccount")).slice(3)).toEqual([
    [1, { all: true }],
    [2, { all: true }],
  ]);
});

test("the outbox poll stops while the window is hidden", async ({ page }) => {
  await twoAccounts(page);
  await page.goto("/");
  await expect.poll(async () => (await recorded(page, "syncAccount")).length).toBe(2);
  const outboxReads = async () => (await recorded(page, "listOutbox")).length;
  // Visible, with queue events (card p2-37): a read on each event, and the
  // safety-net poll every 60 seconds, one read per account.
  let before = await outboxReads();
  await page.clock.runFor(9_000);
  await page.waitForTimeout(100);
  expect(await outboxReads()).toBe(before);
  await page.evaluate(() => window.__nomailerStub?.emit("onQueueChanged"));
  await expect.poll(outboxReads).toBe(before + 2);
  before = await outboxReads();
  await page.clock.runFor(60_000);
  await expect.poll(outboxReads).toBeGreaterThanOrEqual(before + 2);
  // Hidden: no poll.
  await setHidden(page, true);
  await page.clock.runFor(500);
  before = await outboxReads();
  await page.clock.runFor(120_000);
  await page.waitForTimeout(100);
  expect(await outboxReads()).toBe(before);
  // Shown again: a read at once, without waiting for the interval.
  await setHidden(page, false);
  await expect.poll(outboxReads).toBe(before + 2);
});
