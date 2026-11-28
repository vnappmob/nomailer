import type { Locator, Page } from "@playwright/test";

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
