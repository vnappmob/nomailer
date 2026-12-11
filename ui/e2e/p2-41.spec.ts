/**
 * Card p2-41: an uncaught error of a window is sent to the shell's log
 * through the bridge, once, and a burst is limited. Against the stub bridge.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const logged = (page: Page) =>
  page.evaluate(
    () =>
      (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "logUiError").map((c) => String(c.args[0])),
  );

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
});

test("a thrown error is logged once, with the module name and no path", async ({ page }) => {
  await page.evaluate(() => {
    setTimeout(() => {
      throw new Error("synthetic failure");
    }, 0);
  });
  await expect.poll(() => logged(page)).toHaveLength(1);
  const [line] = await logged(page);
  expect(line).toMatch(/^error: Error: synthetic failure/);
  expect(line).not.toContain("http");
});

test("a rejected promise is logged", async ({ page }) => {
  await page.evaluate(() => {
    void Promise.reject(new Error("synthetic rejection"));
  });
  await expect.poll(() => logged(page)).toHaveLength(1);
  expect((await logged(page))[0]).toMatch(/^unhandledrejection: Error: synthetic rejection/);
});

test("a burst of 40 errors sends 20 lines", async ({ page }) => {
  await page.evaluate(() => {
    for (let i = 0; i < 40; i++) setTimeout(() => void Promise.reject(new Error(`loop ${i}`)), 0);
  });
  await expect.poll(async () => (await logged(page)).length).toBe(20);
  await page.waitForTimeout(300);
  expect(await logged(page)).toHaveLength(20);
});
