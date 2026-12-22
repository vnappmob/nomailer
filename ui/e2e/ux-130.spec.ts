/**
 * Card ux-130: a long message list keeps its rows and its place when it is
 * read again, and goes on to its end ("The list during changes" in
 * docs/02-architecture.md). The stub answers at most 500 rows a request, as
 * the shells do.
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen, pinClock } from "./helpers";

interface Store {
  /** Rows the store holds, newest first. */
  total: number;
  /** Rows that arrived on top since the page was opened. */
  arrived: number;
  /** The largest request for rows. */
  largest: number;
  server: number;
}
declare global {
  interface Window {
    __store: Store;
  }
}

async function open(page: Page, total: number, grouped: boolean) {
  await noAutoOpen(page);
  await pinClock(page);
  await page.addInitScript(
    ([total, grouped]) => {
      localStorage.setItem("groupByConversation", String(grouped));
      const store = { total: total as number, arrived: 0, largest: 0, server: 0 };
      window.__store = store;
      const now = Math.floor(Date.now() / 1000);
      // Row 0 is the newest at the start; arrived ones count down from -1.
      const row = (i: number) => ({
        id: 10_000 + i,
        accountId: 1 + (Math.abs(i) % 2),
        subject: `Message ${i}`,
        from: [{ name: `Sender ${i}`, email: "sender@example.test" }],
        receivedAt: now - i * 60,
        unread: false,
        flagged: false,
        preview: "",
        count: 1,
        unreadCount: 0,
      });
      const rows = (offset: unknown, limit: unknown) => {
        const [from, asked] = [Number(offset), Number(limit)];
        store.largest = Math.max(store.largest, asked);
        const out = [];
        const end = Math.min(store.total + store.arrived, from + Math.min(asked, 500));
        for (let i = from; i < end; i++) out.push(row(i - store.arrived));
        return out;
      };
      const boxes = (inbox: number) => [
        { id: inbox, name: "Inbox", role: "inbox", parentId: null, total: total, unread: 0, listComplete: true },
        { id: inbox + 7, name: "Deleted Items", role: "trash", parentId: null, total: 0, unread: 0, listComplete: true },
      ];
      window.__nomailerStubOverrides = {
        listAccounts: [
          { id: 1, name: "Work", username: "minh@example.test", isDefault: true },
          { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false },
        ],
        listMailboxes: (account: unknown) => boxes(account === 1 ? 1 : 21),
        listEmails: (_box: unknown, offset: unknown, limit: unknown) => rows(offset, limit),
        listConversations: (_box: unknown, offset: unknown, limit: unknown) => rows(offset, limit),
        listViewEmails: (_view: unknown, _accounts: unknown, offset: unknown, limit: unknown) => rows(offset, limit),
        listViewConversations: (_accounts: unknown, offset: unknown, limit: unknown) => rows(offset, limit),
        listConversation: (id: unknown) => [row(Number(id) - 10_000)],
        searchLocal: () => Array.from({ length: 30 }, (_, i) => row(i * 2)),
        searchServer: () => Array.from({ length: 30 }, (_, i) => row(100 + i)),
      };
    },
    [total, grouped] as const,
  );
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const list = "#pane-list .viewport";
const size = (page: Page) => page.evaluate((s) => Number(document.querySelector(`${s} li[aria-setsize]`)?.getAttribute("aria-setsize") ?? 0), list);
const scrolled = (page: Page) => page.evaluate((s) => document.querySelector(s)!.scrollTop, list);
const toEnd = (page: Page) => page.evaluate((s) => void (document.querySelector(s)!.scrollTop = 1e9), list);
const emit = (page: Page, name: string, value: unknown) => page.evaluate(([n, v]) => window.__nomailerStub!.emit(n as string, v), [name, value]);

/** Scrolls to the end until `rows` are listed. */
async function load(page: Page, rows: number) {
  await expect
    .poll(async () => {
      await toEnd(page);
      return size(page);
    }, { intervals: [30] })
    .toBeGreaterThanOrEqual(rows);
}

const inboxes = (page: Page) => page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /All Inboxes/ }).first().click();

for (const grouped of [false, true]) {
  for (const view of [false, true]) {
    test(`${view ? "All Inboxes" : "a folder"} ${grouped ? "by conversation" : "by message"} keeps its rows and place past 500 when mail is synced`, async ({ page }) => {
      await open(page, 1300, grouped);
      if (view) await inboxes(page);
      await load(page, 1000);
      const before = await size(page);
      const at = await scrolled(page);
      await emit(page, "onMailChanged", 1);
      await page.waitForTimeout(300);
      expect(await size(page)).toBeGreaterThanOrEqual(before);
      expect(await scrolled(page)).toBe(at);
      expect(await page.evaluate(() => window.__store.largest)).toBeLessThanOrEqual(500);
      await load(page, 1300);
      await page.waitForTimeout(100);
      expect(await size(page)).toBe(1300);
    });
  }
}

for (const view of [false, true]) {
  test(`${view ? "All Inboxes" : "a folder"} goes on to its end after a page that repeated rows`, async ({ page }) => {
    await open(page, 900, false);
    if (view) await inboxes(page);
    await expect.poll(() => size(page)).toBe(200);
    // Five messages arrived that no event has announced yet: the next page starts with rows already listed.
    await page.evaluate(() => void (window.__store.arrived = 5));
    await load(page, 895);
  });
}

test("All Inboxes goes on when the background download adds to it", async ({ page }) => {
  await open(page, 250, false);
  await inboxes(page);
  await load(page, 250);
  await page.waitForTimeout(100);
  await page.evaluate(() => void (window.__store.total = 700));
  await emit(page, "onMailCoverage", { accountId: 2, mailboxId: 21, stored: 700, total: 900, done: false });
  await load(page, 700);
});

test("search results found by the server stay when mail is synced", async ({ page }) => {
  await open(page, 300, false);
  await page.getByRole("searchbox").first().fill("message");
  await page.keyboard.press("Enter");
  await expect.poll(() => size(page)).toBe(60);
  await toEnd(page);
  const at = await scrolled(page);
  await emit(page, "onMailChanged", 1);
  await page.waitForTimeout(300);
  expect(await size(page)).toBe(60);
  expect(await scrolled(page)).toBe(at);
});

test("one server's search results that arrive while another's are read again are kept", async ({ page }) => {
  await open(page, 300, false);
  await inboxes(page);
  await page.evaluate(() => {
    const overrides = window.__nomailerStubOverrides as Record<string, (...args: unknown[]) => unknown>;
    const [local, server, conversation] = [overrides.searchLocal!, overrides.searchServer!, overrides.listConversation!];
    const after = (ms: number, answer: () => unknown) => new Promise((done) => setTimeout(() => done(answer()), ms));
    overrides.searchLocalIn = local;
    // Personal's server answers while the rows Work's server found are read from the store again.
    overrides.searchServer = (account) =>
      account === 1 ? server() : after(1200, () => (server() as { id: number }[]).map((r) => ({ ...r, id: r.id + 100 })));
    overrides.listConversation = (id) => after(2000, () => conversation(id));
  });
  await page.getByRole("searchbox").first().fill("message");
  await page.keyboard.press("Enter");
  await expect.poll(() => size(page)).toBe(60);
  await emit(page, "onMailChanged", 1);
  await expect.poll(() => size(page), { intervals: [20] }).toBe(90);
  await page.waitForTimeout(2500);
  expect(await size(page)).toBe(90);
});

/** The Unread list of the folder: the store lists rows read since only while the window holds them. */
async function openUnread(page: Page) {
  await open(page, 1000, false);
  await page.evaluate(() => {
    const overrides = window.__nomailerStubOverrides as Record<string, (...args: unknown[]) => unknown>;
    const rows = overrides.listEmails!;
    const read = new Set<unknown>();
    overrides.setRead = (id) => void read.add(id);
    overrides.listEmails = (box, offset, limit, sort) =>
      (rows(box, 0, 500) as { id: number }[])
        .concat(rows(box, 500, 500) as { id: number }[])
        .filter((r) => !read.has(r.id) || !!(sort as { held?: number[] } | null)?.held?.includes(r.id))
        .slice(Number(offset), Number(offset) + Math.min(Number(limit), 500))
        .map((r) => ({ ...r, unread: true }));
  });
  await page.getByRole("button", { name: /^Filter/ }).click();
  await page.getByRole("menuitemradio", { name: "Unread" }).click();
  await expect.poll(() => size(page)).toBe(200);
  await page.locator("#row-10003").click();
  await expect.poll(() => page.evaluate(() => (window.__nomailerStub!.calls as { method: string }[]).some((c) => c.method === "setRead"))).toBe(true);
  await page.waitForTimeout(100);
}

test("the Unread list does not grow each time it is read again", async ({ page }) => {
  await openUnread(page);
  const before = await size(page);
  for (let i = 0; i < 5; i++) {
    await emit(page, "onMailChanged", 1);
    await page.waitForTimeout(80);
  }
  expect(await size(page)).toBe(before);
  await expect(page.locator("#row-10003")).toBeVisible();
});

test("the next page of the Unread list leaves no message out", async ({ page }) => {
  await openUnread(page);
  await load(page, 1000);
  await page.waitForTimeout(100);
  expect(await size(page)).toBe(1000);
});

test("a list read for the earlier search scope does not replace the results of the new one", async ({ page }) => {
  await open(page, 300, false);
  await page.evaluate(() => {
    const overrides = window.__nomailerStubOverrides as Record<string, (...args: unknown[]) => unknown>;
    const local = overrides.searchLocal!;
    overrides.searchServer = () => [];
    // One account answers late and with 30 rows, all accounts at once with 7.
    overrides.searchLocal = () => {
      const wait = (window as unknown as { __slow?: number }).__slow ?? 0;
      return new Promise((done) => setTimeout(() => done(local()), wait));
    };
    overrides.searchLocalIn = () => (local() as unknown[]).slice(0, 7);
  });
  await page.getByRole("searchbox").first().fill("message");
  await page.keyboard.press("Enter");
  await expect.poll(() => size(page)).toBe(30);
  await page.evaluate(() => void ((window as unknown as { __slow: number }).__slow = 800));
  await emit(page, "onMailChanged", 1);
  await page.waitForTimeout(50);
  await page.getByRole("radio", { name: "All accounts" }).click();
  await expect.poll(() => size(page)).toBe(7);
  await page.waitForTimeout(1200);
  expect(await size(page)).toBe(7);
});

test("reading 5,000 rows again does not hold up the window", async ({ page }) => {
  await open(page, 6000, false);
  await load(page, 5000);
  const result = await page.evaluate(async () => {
    const at = performance.now();
    let [last, longest] = [at, 0];
    let on = true;
    const frame = () => {
      const now = performance.now();
      longest = Math.max(longest, now - last);
      last = now;
      if (on) requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
    const calls = () => (window.__nomailerStub!.calls as { method: string }[]).filter((c) => c.method === "listEmails").length;
    const before = calls();
    window.__nomailerStub!.emit("onMailChanged", 1);
    // Until no page has been asked for in 200 ms.
    let [seen, quiet, ended] = [before, performance.now(), at];
    while (performance.now() - quiet < 200) {
      await new Promise((r) => setTimeout(r, 5));
      if (calls() !== seen) {
        seen = calls();
        quiet = ended = performance.now();
      }
    }
    on = false;
    return { pages: seen - before, asked: ended - at, longest };
  });
  console.log(`PERF refresh of ${await size(page)} rows: ${result.pages} pages, last asked after ${result.asked.toFixed(0)} ms, longest frame ${result.longest.toFixed(0)} ms`);
  expect(await size(page)).toBeGreaterThanOrEqual(5000);
  expect(result.longest).toBeLessThan(200);
});
