/**
 * Card perf-09: a window left alone does no work. Timers that read the local
 * store assign what they read to state; when it is the same data nothing may
 * change on the page (no DOM change, so no style, layout or paint), and a
 * shell that wakes snoozed mail itself needs no timer in the window.
 * Playwright's WebKit. The first test guards the result (nothing changes on
 * an idle page); it also passes without the outbox change, because the stub
 * has no command bar with hidden commands: the command bar's rule is checked
 * by `commandShape` in `ui/tests/commandFit.test.mjs`, and the effect on the
 * real WKWebView was measured in the release app (card perf-09 notes).
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

const item = (id: number) => ({
  draftId: id,
  subject: "Waiting",
  to: [{ name: "Minh", email: "minh@example.test" }],
  sending: true,
  failed: false,
  attempts: 1,
  error: null,
  errorKind: null,
  sendAt: null,
  held: false,
  cancelling: false,
});

/** Records every timer the page starts and every DOM change after start-up. */
async function watch(page: Page) {
  await page.addInitScript(() => {
    const w = window as unknown as { __timers: string[]; __changes: number };
    w.__timers = [];
    w.__changes = 0;
    for (const name of ["setInterval"] as const) {
      const orig = window[name].bind(window);
      window[name] = ((fn: TimerHandler, ms?: number, ...a: unknown[]) => {
        w.__timers.push(`${name} ${ms}`);
        return orig(fn, ms, ...a);
      }) as typeof window.setInterval;
    }
    addEventListener("DOMContentLoaded", () => {
      new MutationObserver((list) => (w.__changes += list.length)).observe(document, {
        subtree: true,
        childList: true,
        attributes: true,
        characterData: true,
      });
    });
  });
}

async function idle(page: Page, seconds: number) {
  await page.waitForTimeout(1500);
  await page.evaluate(() => ((window as unknown as { __changes: number }).__changes = 0));
  for (let i = 0; i < seconds; i++) await page.clock.runFor(1000);
  await page.waitForTimeout(300);
  return page.evaluate(() => (window as unknown as { __changes: number }).__changes);
}

test("polls that read the same outbox again change nothing on the page", async ({ page }) => {
  test.setTimeout(120_000);
  await pinClock(page);
  await watch(page);
  await page.addInitScript((o) => {
    // A new array of equal items at every read, as the shell's answer is.
    window.__nomailerStubOverrides = { listOutbox: () => [o] };
  }, item(7));
  await page.goto("/");
  expect(await idle(page, 300)).toBe(0);
});

test("a shell that wakes snoozed mail itself leaves no 30 s timer in the window", async ({ page }) => {
  await pinClock(page);
  await watch(page);
  await page.addInitScript(() => {
    window.__nomailerStubProps = { shellWakesSnoozed: true };
  });
  await page.goto("/");
  await page.waitForTimeout(1500);
  const timers = await page.evaluate(() => (window as unknown as { __timers: string[] }).__timers);
  // The page's own 60 s outbox safety net and the dev server's client remain; no 30 s timer of the page.
  expect(timers.filter((t) => t === "setInterval 30000").length).toBeLessThanOrEqual(1);
});

test("a core in the page still wakes snoozed mail on a timer", async ({ page }) => {
  await pinClock(page);
  await watch(page);
  await page.goto("/");
  await page.waitForTimeout(1500);
  const timers = await page.evaluate(() => (window as unknown as { __timers: string[] }).__timers);
  expect(timers.filter((t) => t === "setInterval 30000").length).toBeGreaterThanOrEqual(2);
});
