/**
 * The message list with a synthetic 50,000-message folder (card p1-exit-01;
 * targets in docs/01-vision-and-scope.md). The stub answers every page
 * instantly, so these numbers are the UI's own share: Svelte, the list's
 * layout and WebKit's painting. The store's share is measured by
 * `perf_50k` in crates/store-sqlite. Times print as `PERF` lines; the limits
 * below are the targets, so a test fails only on a clear regression.
 */
import { expect, test, type Page } from "@playwright/test";

const TOTAL = 50_000;

/** Installs a 50,000-row Inbox and a 50,000-row Archive in the stub, and a timer for painted rows. */
async function largeFolders(page: Page) {
  await page.addInitScript((total) => {
    const now = Math.floor(Date.now() / 1000);
    const row = (box: number, i: number) => ({
      id: box * 1_000_000 + i,
      subject: `Synthetic subject ${i}`,
      from: [{ name: `Sender ${i % 400}`, email: `sender${i % 400}@example.test` }],
      receivedAt: now - i * 600,
      unread: i % 3 === 0,
      flagged: i % 50 === 0,
      preview: `Preview of synthetic message ${i}.`,
      count: 1 + (i % 3),
      unreadCount: i % 3 === 0 ? 1 : 0,
    });
    const page = (box: unknown, offset: unknown, limit: unknown) => {
      const b = Number(box);
      if (b !== 1 && b !== 4) return [];
      const start = Number(offset);
      const end = Math.min(total, start + Number(limit));
      const rows = [];
      for (let i = start; i < end; i++) rows.push(row(b, i));
      return rows;
    };
    const box = (id: number, name: string, role: string | null) => ({
      id,
      name,
      role,
      parentId: null,
      total: id === 1 || id === 4 ? total : 0,
      unread: id === 1 || id === 4 ? Math.ceil(total / 3) : 0,
      listComplete: true,
    });
    window.__nomailerStubOverrides = {
      listMailboxes: [
        box(1, "Inbox", "inbox"),
        box(2, "Drafts", "drafts"),
        box(3, "Sent", "sent"),
        box(4, "Archive", "archive"),
        box(5, "Trash", "trash"),
      ],
      listConversations: page,
      listEmails: page,
      listConversation: (id: unknown) => [row(Math.floor(Number(id) / 1_000_000), Number(id) % 1_000_000)],
    };
    // The time the first row of the list was in the document.
    const marks = { firstRow: 0 };
    (window as unknown as { __perf: typeof marks }).__perf = marks;
    new MutationObserver((_, observer) => {
      if (document.querySelector("button.row")) {
        marks.firstRow = performance.now();
        observer.disconnect();
      }
    }).observe(document, { childList: true, subtree: true });
  }, TOTAL);
}

type Step =
  | { kind: "click"; selector: string; until: string }
  | { kind: "scrollEnd"; list: string; loaded: number }
  | { kind: "jump"; list: string; at: number };

/** Milliseconds from the step until its result is in the document and one more frame was drawn, measured in the page. */
async function untilPainted(page: Page, step: Step): Promise<number> {
  return page.evaluate(
    (s) =>
      new Promise<number>((resolve, reject) => {
        const list = s.kind === "click" ? null : (document.querySelector(s.list) as HTMLElement);
        const setSize = () => Number(list?.querySelector("li[aria-setsize]")?.getAttribute("aria-setsize") ?? 0);
        const rowInMiddle = () => {
          if (!list) return false;
          const r = list.getBoundingClientRect();
          const el = document.elementFromPoint(r.left + 40, r.top + r.height / 2);
          return !!el?.closest("button.row");
        };
        const done = () =>
          s.kind === "click" ? !!document.querySelector(s.until) : s.kind === "scrollEnd" ? setSize() > s.loaded : rowInMiddle();
        const start = performance.now();
        if (s.kind === "click") (document.querySelector(s.selector) as HTMLElement).click();
        else if (list) {
          list.scrollTop = s.kind === "scrollEnd" ? list.scrollHeight : s.at * (list.scrollHeight - list.clientHeight);
          list.dispatchEvent(new Event("scroll"));
        }
        const frame = () => {
          if (done()) requestAnimationFrame(() => resolve(performance.now() - start));
          else if (performance.now() - start > 10_000) reject(new Error(`not done: ${JSON.stringify(s)}`));
          else requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
      }),
    step,
  );
}

function report(label: string, ms: number) {
  console.log(`PERF ui ${label}: ${ms.toFixed(1)} ms`);
}

test("a 50,000-message folder paints, switches, scrolls and selects within the targets", async ({ page }) => {
  test.setTimeout(240_000);
  await largeFolders(page);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  const firstRow = await page.evaluate(() => (window as unknown as { __perf: { firstRow: number } }).__perf.firstRow);
  // From navigation, in the Vite development server (modules unbundled): an upper bound.
  report("first rows in the document after navigation (dev server)", firstRow);
  expect(firstRow).toBeLessThan(1000);

  // Switching folders: from the click to the other folder's rows painted.
  const archive = page.locator(".tree").getByText("Archive", { exact: true });
  await archive.evaluate((el) => el.setAttribute("data-perf", "archive"));
  const inbox = page.locator(".tree").getByText("Inbox", { exact: true });
  await inbox.evaluate((el) => el.setAttribute("data-perf", "inbox"));
  const switches: number[] = [];
  for (let i = 0; i < 5; i++) {
    const [to, id] = i % 2 === 0 ? ["archive", "#row-4000000"] : ["inbox", "#row-1000000"];
    switches.push(
      await untilPainted(page, { kind: "click", selector: `[data-perf="${to}"]`, until: id }),
    );
  }
  report(`folder switch (5 switches, each)`, Math.max(...switches));
  console.log(`PERF ui   switches: ${switches.map((s) => s.toFixed(1)).join(", ")} ms`);
  expect(Math.max(...switches)).toBeLessThan(100);

  // Scrolling through the folder: each jump to the end of the loaded rows
  // asks for the next page; continue until all 50,000 are loaded.
  const list = ".viewport";
  const started = Date.now();
  let worstStep = 0;
  let steps = 0;
  const stepTimes: number[] = [];
  for (;;) {
    const loaded = await page.locator(`${list} li[aria-setsize]`).first().getAttribute("aria-setsize");
    if (Number(loaded) >= TOTAL) break;
    const step = await untilPainted(page, { kind: "scrollEnd", list, loaded: Number(loaded) });
    worstStep = Math.max(worstStep, step);
    stepTimes.push(step);
    steps += 1;
  }
  report(`load all ${TOTAL} rows by scrolling (${steps} pages), slowest page`, worstStep);
  console.log(`PERF ui   wall time for all pages: ${Date.now() - started} ms`);
  for (let i = 0; i < stepTimes.length; i += 25) {
    console.log(`PERF ui   page ${i + 1} (${(i + 1) * 200} rows loaded before): ${stepTimes[i]!.toFixed(1)} ms`);
  }
  expect(worstStep).toBeLessThan(100);

  // Random jumps through the full list, as a dragged scrollbar does.
  const jumps: number[] = [];
  for (const at of [0.5, 0.1, 0.9, 0.3, 0.99, 0.0]) {
    jumps.push(await untilPainted(page, { kind: "jump", list, at }));
  }
  report("jump to any position with 50,000 rows loaded, slowest", Math.max(...jumps));
  expect(Math.max(...jumps)).toBeLessThan(100);

  // Selecting the last row of the full list (the Archive after five switches).
  await page.evaluate((l) => {
    const v = document.querySelector(l)!;
    v.scrollTop = v.scrollHeight;
    v.dispatchEvent(new Event("scroll"));
  }, list);
  const lastId = `#row-${4_000_000 + TOTAL - 1}`;
  await expect(page.locator(lastId)).toBeVisible();
  const select = await untilPainted(page, { kind: "click", selector: lastId, until: `${lastId}.active` });
  report("select a row with 50,000 rows loaded", select);
  expect(select).toBeLessThan(100);

  // A sync in the background (push) reads the shown rows again: with all
  // 50,000 shown, the longest the page cannot draw a frame.
  const refresh = await page.evaluate(
    () =>
      new Promise<{ total: number; longestFrame: number }>((resolve) => {
        const stub = window.__nomailerStub!;
        const before = stub.calls.length;
        const start = performance.now();
        let last = start;
        let longest = 0;
        let asked = false;
        const frame = (t: number) => {
          longest = Math.max(longest, t - last);
          last = t;
          asked ||= stub.calls.slice(before).some((c) => c.method === "listConversations");
          const settled = asked && stub.calls.slice(before).some((c) => c.method === "getRules");
          if (settled || t - start > 10_000) resolve({ total: t - start, longestFrame: longest });
          else requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
        stub.emit("onMailChanged", 1);
      }),
  );
  report("background refresh with 50,000 rows shown, until done", refresh.total);
  report("background refresh with 50,000 rows shown, longest frame", refresh.longestFrame);
  expect(refresh.longestFrame).toBeLessThan(500);
  await expect(page.locator(".reading, .reader, iframe.body").first()).toBeAttached();
});
