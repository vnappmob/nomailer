import type { Page } from "@playwright/test";

/** Methods the stub bridge was called with, in order. */
export async function calls(page: Page): Promise<string[]> {
  return page.evaluate(() => (window.__nomailerStub?.calls ?? []).map((c) => c.method));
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
