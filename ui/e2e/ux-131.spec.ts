/**
 * Card ux-131: the wheel scrolls the pane under the pointer, wherever it is
 * over the pane ("Native window behaviour", Scrolling, in
 * docs/02-architecture.md). Chromium, which WebView2 on Windows is built on,
 * does not pass a wheel on past an element that only clips and contains its
 * overscroll. Run it with NOMAILER_E2E_BROWSER=chrome as well: WebKit passes
 * with the fault in place.
 */
import { expect, test, type Page } from "@playwright/test";

/** Turns the wheel over the middle of `over` and tells how far `pane` went. */
async function wheel(page: Page, over: string, pane: string): Promise<number> {
  const box = (await page.locator(over).first().boundingBox())!;
  await page.mouse.move(box.x + Math.min(40, box.width / 2), box.y + Math.min(60, box.height / 2));
  const scroller = page.locator(pane).first();
  expect(await scroller.evaluate((e) => e.scrollHeight > e.clientHeight + 20), `${pane} has something to scroll`).toBe(true);
  await page.mouse.wheel(0, 120);
  await page.waitForTimeout(400);
  return scroller.evaluate((e) => e.scrollTop);
}

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 380 });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
});

test("the wheel over the text of a message row scrolls the list", async ({ page }) => {
  expect(await wheel(page, "button.row .subject", ".viewport")).toBeGreaterThan(0);
});

test("the wheel over an open message scrolls the reading pane", async ({ page }) => {
  await page.locator("button.row").first().click();
  await page.waitForTimeout(500);
  const pane = await page.evaluate(() => {
    const frame = document.querySelector("iframe");
    if (!frame) return null;
    // Long enough to scroll, whatever the stub's message holds.
    (frame.parentElement as HTMLElement).style.minHeight = "1500px";
    for (let e = frame.parentElement; e; e = e.parentElement) {
      if (/(auto|scroll)/.test(getComputedStyle(e).overflowY)) {
        e.setAttribute("data-pane", "");
        return e.className;
      }
    }
    return null;
  });
  expect(pane, "the message is in a scrolling pane").not.toBeNull();
  expect(await wheel(page, "iframe", "[data-pane]")).toBeGreaterThan(0);
});

test("no element that only clips holds the wheel back in Chromium", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "WebKit passes the wheel on past such an element");
  for (const path of ["/", "/?window=settings", "/?window=reminders", "/?window=composer&draft=100"]) {
    await page.goto(path);
    await page.waitForTimeout(500);
    const held = await page.evaluate(() =>
      [...document.querySelectorAll("body *")]
        .filter((e) => {
          const s = getComputedStyle(e);
          return s.overflowY === "hidden" && s.overscrollBehaviorY !== "auto";
        })
        .map((e) => `${e.tagName}.${e.className}`),
    );
    expect(held, path).toEqual([]);
  }
});
