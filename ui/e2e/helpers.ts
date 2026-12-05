import { expect, type Locator, type Page } from "@playwright/test";

/**
 * The instant the e2e tests run at: Wednesday 2026-11-18, 12:00 local time.
 * The stub bridge's synthetic mail and events are dated relative to "now", so
 * a test that reads the real clock passes or fails with the day it runs on:
 * after midnight "Today" turns into "Yesterday", and on a Saturday or Sunday
 * the Work week and Week views open on the coming week (`todayAnchor`) and
 * leave today's events off the grid. Specs that look at dates therefore call
 * {@link pinClock} before the page loads. `NOMAILER_E2E_NOW` (anything `Date`
 * parses, read as local time when it has no offset) moves the instant, to run
 * the suite at awkward ones (see "Test automation" in docs/02-architecture.md).
 */
export const PINNED_NOW = new Date(
  (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env.NOMAILER_E2E_NOW ??
    new Date(2026, 10, 18, 12, 0),
);

/** Fixes the page's clock at {@link PINNED_NOW} (it keeps running from there); call before `page.goto`. */
export async function pinClock(page: Page, at: Date = PINNED_NOW): Promise<void> {
  await page.clock.install({ time: at });
}

/** Methods the stub bridge was called with, in order. */
export async function calls(page: Page): Promise<string[]> {
  return page.evaluate(() => (window.__nomailerStub?.calls ?? []).map((c) => c.method));
}

/**
 * Drags `from` onto `to` with real mouse events, `offsetY` pixels below the
 * top of `to` (card ux-51). The shell takes HTML5 drops in the desktop app,
 * so accounts are reordered from pointer events (`lib/rowDrag.ts`); this
 * checks on the way that the ghost follows the pointer and that the window's
 * file-drop overlay stays away.
 */
export async function dragWithMouse(page: Page, from: Locator, to: Locator, offsetY: number): Promise<void> {
  const a = await from.boundingBox();
  const b = await to.boundingBox();
  if (!a || !b) throw new Error("nothing to drag");
  const x = a.x + a.width / 2;
  const y = a.y + a.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 3, y - 8, { steps: 3 });
  await page.mouse.move(b.x + b.width / 2, b.y + offsetY, { steps: 12 });
  if ((await page.locator(".drag-ghost").count()) !== 1) throw new Error("no drag ghost while dragging");
  if ((await page.locator(".drop-target").count()) !== 0) throw new Error("the file-drop overlay appeared");
  await page.mouse.up();
  if ((await page.locator(".drag-ghost").count()) !== 0) throw new Error("the ghost stayed after the drop");
}

/**
 * Records, for every `contextmenu`, `keydown`, `dragstart`, `dragover` and
 * `drop` event, whether a handler prevented its default once dispatch is
 * over, in `window.__prevented`.
 */
export async function watchDefaults(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const seen: Record<string, boolean[]> = {};
    (window as unknown as { __prevented: Record<string, boolean[]> }).__prevented = seen;
    for (const type of ["contextmenu", "keydown", "dragstart", "dragover", "drop"]) {
      window.addEventListener(
        type,
        (e) => {
          setTimeout(() => (seen[type] ??= []).push(e.defaultPrevented), 0);
        },
        true,
      );
    }
  });
}

/** Whether the last event of a type was prevented. */
export async function lastPrevented(page: Page, type: string): Promise<boolean | undefined> {
  await page.waitForTimeout(50);
  return page.evaluate((t) => {
    const list = (window as unknown as { __prevented: Record<string, boolean[]> }).__prevented[t] ?? [];
    return list[list.length - 1];
  }, type);
}

declare global {
  interface Window {
    __nomailerStub?: { calls: { method: string; args: unknown[] }[]; emit(m: string, p?: unknown): void };
  }
}

/**
 * Opens the details sheet of an account in Settings > Accounts (card ux-64) by a click on its row:
 * the named account's, or the first one's.
 */
export async function openDetails(page: Page, name?: string, tab?: string) {
  const row = name ? page.locator("[data-account-row]").filter({ hasText: name }).first() : page.locator("[data-account-row]").first();
  await row.locator("[data-open-details]").click();
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await expect(sheet).toBeVisible();
  if (tab) await sheet.getByRole("tab", { name: tab }).click();
  return sheet;
}

/**
 * Starts with "Don't show a message" for "When a folder opens" (card ux-29), for specs that
 * look at an empty reading pane or pick the first message themselves; call before `page.goto`.
 */
export async function noAutoOpen(page: Page): Promise<void> {
  await page.addInitScript(() => {
    try {
      if (localStorage.getItem("whenFolderOpens") === null) localStorage.setItem("whenFolderOpens", "none");
    } catch {
      // The default then applies.
    }
  });
}
