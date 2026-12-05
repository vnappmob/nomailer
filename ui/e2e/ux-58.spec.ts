/**
 * Card ux-58: opening a conversation marks read every unread message the view
 * shows expanded at open, under the "Mark as read" setting. Uses the stub's
 * synthetic conversation of five messages (ids 9001 to 9005); 9002, 9003 and
 * 9005 are unread, so they open expanded, while 9001 and 9004 are read and
 * collapsed.
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

type Recorded = { method: string; args: unknown[] };

const setReads = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "setRead").map((c) => [c.args[0], c.args[1]]),
  );

async function open(page: Page, delay: string) {
  await page.addInitScript((d) => {
    localStorage.setItem("markReadAfter", d);
    window.__nomailerStubConversation = { size: 5, unread: [1, 2, 4] };
    // The stub's conversation is fixed; keep its read state so the list follows the writes.
    const read = new Set<number>();
    const rows = () => {
      const base = 9001;
      return [0, 1, 2, 3, 4].map((i) => ({
        id: base + i,
        subject: "Re: Warehouse move timeline",
        from: [{ name: "Avery Example", email: "sender0@example.test" }],
        receivedAt: 1_700_000_000 + i * 3600,
        unread: [1, 2, 4].includes(i) && !read.has(base + i),
        flagged: false,
        preview: `Message ${i + 1}.`,
      }));
    };
    window.__nomailerStubOverrides = {
      setRead: (id: unknown, r: unknown) => {
        if (r) read.add(Number(id));
        return undefined;
      },
      listConversation: (id: unknown) => (Number(id) >= 9001 && Number(id) <= 9005 ? rows() : []),
      listConversations: (box: unknown, offset: unknown) => {
        if (Number(box) !== 1 || offset !== 0) return [];
        const r = rows();
        const newest = r[r.length - 1]!;
        const other = { id: 7001, subject: "Another thread", from: [{ name: "Blake Example", email: "sender1@example.test" }], receivedAt: 1_600_000_000, unread: false, flagged: false, preview: "Other.", count: 1, unreadCount: 0 };
        return [{ ...newest, count: r.length, unreadCount: r.filter((x) => x.unread).length }, other];
      },
    };
  }, delay);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const ids = (page: Page) => setReads(page).then((r) => r.map((x) => x[0]).sort());

test("at once: every expanded unread message becomes read and the row is read", async ({ page }) => {
  await open(page, "0");
  await expect(page.locator("button.row").first()).toHaveClass(/unread/);
  await page.locator("button.row").first().click();
  await expect.poll(() => ids(page)).toEqual([9002, 9003, 9005]);
  await expect(page.locator("button.row").first()).not.toHaveClass(/unread/);
});

test("after a delay: nothing before it, everything after it", async ({ page }) => {
  await open(page, "1");
  await page.locator("button.row").first().click();
  await expect(page.locator(".thread")).toBeVisible();
  await page.waitForTimeout(500);
  expect(await ids(page)).toEqual([]);
  await expect.poll(() => ids(page), { timeout: 4000 }).toEqual([9002, 9003, 9005]);
  await expect(page.locator("button.row").first()).not.toHaveClass(/unread/);
});

test("switching away before the delay marks nothing", async ({ page }) => {
  await open(page, "1");
  await page.locator("button.row").first().click();
  await expect(page.locator(".thread")).toBeVisible();
  await page.locator("button.row").nth(1).click();
  await page.waitForTimeout(1600);
  expect((await ids(page)).filter((i) => Number(i) >= 9001 && Number(i) <= 9005)).toEqual([]);
});

test("never: nothing is marked", async ({ page }) => {
  await open(page, "-1");
  await page.locator("button.row").first().click();
  await expect(page.locator(".thread")).toBeVisible();
  await page.waitForTimeout(800);
  expect(await ids(page)).toEqual([]);
});
