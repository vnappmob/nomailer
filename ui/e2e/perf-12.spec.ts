/**
 * Card perf-12 (D111), against the stub bridge (synthetic data only): the
 * store is searched as the user types, one query at a time, the server only
 * when the typing stops, and an older answer never replaces a newer one. The
 * timings of the real app are not shown by these tests.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

/** Answers each local search after `localMs`, with one row naming its text; none for text with "z". */
async function start(page: Page, localMs: number) {
  await page.addInitScript((ms) => {
    const row = (id: number, subject: string) => ({
      id,
      subject,
      from: [{ name: "Avery", email: "avery@example.test" }],
      to: [],
      receivedAt: 1_790_000_000 - id,
      unread: false,
      flagged: false,
      preview: "",
    });
    window.__nomailerStubOverrides = {
      // Text with "z" is found by the server only.
      searchLocal: (_account: unknown, text: unknown) =>
        new Promise((done) =>
          setTimeout(() => done(String(text).startsWith("z") ? [] : [row(900, `local ${String(text)}`)]), ms),
        ),
      searchServer: (_account: unknown, text: unknown) => [row(901, `server ${String(text)}`)],
    };
  }, localMs);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const calls = (page: Page, method: string) =>
  page.evaluate(
    (m) =>
      ((window.__nomailerStub?.calls ?? []) as Recorded[])
        .filter((c) => c.method === m)
        .map((c) => c.args[1] as string),
    method,
  );

const box = (page: Page) => page.getByRole("searchbox", { name: "Search mail, calendar and contacts" });

test("local results show while typing; the server is asked once, when the typing stops", async ({ page }) => {
  await start(page, 0);
  await box(page).pressSequentially("hop", { delay: 60 });
  await expect(page.locator("button.row", { hasText: "server hop" })).toBeVisible();
  await expect(page.locator("button.row", { hasText: "local hop" })).toBeVisible();
  expect(await calls(page, "searchServer")).toEqual(["hop"]);
  // One query for each key, and one again for the server's pause at most.
  expect((await calls(page, "searchLocal")).slice(0, 3)).toEqual(["h", "ho", "hop"]);
});

test("slow queries do not queue behind the typing, and an older one does not stay", async ({ page }) => {
  await start(page, 150);
  await box(page).pressSequentially("abcdefgh", { delay: 30 });
  await expect(page.locator("button.row", { hasText: "local abcdefgh" })).toBeVisible();
  await expect(page.locator("button.row", { hasText: "server abcdefgh" })).toBeVisible();
  const asked = await calls(page, "searchLocal");
  expect(asked.length).toBeLessThan(6);
  expect(asked.at(-1)).toBe("abcdefgh");
  await expect(page.locator("button.row")).toHaveCount(2);
});

test("the list does not empty between two keys when only the server finds the text", async ({ page }) => {
  await start(page, 0);
  await page.evaluate(() => {
    const seen = window as unknown as { emptied: boolean };
    seen.emptied = false;
    // Only while keys follow each other: once the typing stops, the list may
    // be empty until the server answers.
    let lastKey = performance.now();
    document.addEventListener("keydown", () => (lastKey = performance.now()), true);
    new MutationObserver(() => {
      if (performance.now() - lastKey < 150 && document.querySelector("button.row") === null) seen.emptied = true;
    }).observe(document.body, { childList: true, subtree: true });
  });
  await box(page).pressSequentially("zzz", { delay: 60 });
  await expect(page.locator("button.row", { hasText: "server zzz" })).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { emptied: boolean }).emptied)).toBe(false);
});

test("clearing the field while a query runs leaves the folder shown", async ({ page }) => {
  await start(page, 300);
  await box(page).pressSequentially("ab");
  await box(page).fill("");
  await page.waitForTimeout(700);
  await expect(page.locator("button.row", { hasText: "local" })).toHaveCount(0);
  await expect(page.locator("button.row").first()).toBeVisible();
});
