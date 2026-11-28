// Snooze and pin (card ux-56, D61) with the stub bridge: the context menu,
// the command bar, the "Choose a date…" dialog, the Snoozed folder and the
// pin mark. The stub lists pinned rows first, as the stores do.
import { expect, test, type Page } from "@playwright/test";

interface Recorded {
  method: string;
  args: unknown[];
}

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const row = (page: Page, subject: string) => page.locator("button.row", { hasText: subject });

test("a message is pinned from the context menu, listed first with the mark, and unpinned", async ({ page }) => {
  await page.goto("/");
  await row(page, "Build report").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Pin", exact: true }).click();
  await expect.poll(async () => (await argsOf(page, "pinEmail")).map((a) => [a[0], a[1], a[2]])).toEqual([[13, 1, true]]);
  await expect(row(page, "Build report").getByLabel("Pinned")).toBeVisible();
  await expect(page.locator("button.row").first()).toContainText("Build report");
  await row(page, "Build report").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Unpin" }).click();
  await expect.poll(async () => (await argsOf(page, "pinEmail")).length).toBe(2);
  await expect(row(page, "Build report").getByLabel("Pinned")).toHaveCount(0);
});

test("the command bar pins the open message", async ({ page }) => {
  await page.goto("/");
  await row(page, "Build report").click();
  const bar = page.getByRole("toolbar", { name: "Mail commands" });
  await bar.getByRole("button", { name: "Pin", exact: true }).click();
  await expect.poll(async () => (await argsOf(page, "pinEmail")).map((a) => [a[0], a[2]])).toEqual([[13, true]]);
  await expect(bar.getByRole("button", { name: "Unpin" })).toHaveAttribute("aria-pressed", "true");
});

test("snoozing a message moves it to the Snoozed folder, where it can be unsnoozed", async ({ page }) => {
  await page.goto("/");
  await row(page, "Build report").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Snooze" }).click();
  const menu = page.getByRole("menu", { name: "Snooze" });
  await expect(menu.getByRole("menuitem", { name: /^Tomorrow/ })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: /^Next week/ })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Choose a date…" })).toBeVisible();
  const before = Date.now() / 1000;
  await menu.getByRole("menuitem", { name: /^Tomorrow/ }).click();
  await expect.poll(async () => (await argsOf(page, "snoozeEmail")).length).toBe(1);
  const [[id, from, until]] = (await argsOf(page, "snoozeEmail")) as [number, number, number, boolean][];
  expect([id, from]).toEqual([13, 1]);
  expect(until).toBeGreaterThan(before);
  expect(until - before).toBeLessThan(2 * 86_400);
  await expect(page.getByText(/^Snoozed until /)).toBeVisible();
  await expect(row(page, "Build report")).toHaveCount(0);

  await page.getByRole("button", { name: /^Snoozed/ }).first().click();
  const snoozed = row(page, "Build report");
  await expect(snoozed).toBeVisible();
  await expect(snoozed.getByText(/^Until /)).toBeVisible();
  await snoozed.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Unsnooze" }).click();
  await expect.poll(() => argsOf(page, "unsnoozeEmail")).toEqual([[13]]);
  await expect(page.getByText("Moved back to the Inbox.")).toBeVisible();
});

test("Choose a date… refuses a past time and snoozes until the chosen one", async ({ page }) => {
  await page.goto("/");
  await row(page, "Build report").click();
  await page.getByRole("toolbar", { name: "Mail commands" }).getByRole("button", { name: "Snooze" }).click();
  await page.getByRole("menuitem", { name: "Choose a date…" }).click();
  const dialog = page.getByRole("dialog", { name: "Snooze until" });
  await expect(dialog).toBeVisible();
  const date = dialog.getByRole("combobox", { name: "Snooze until date" });
  await date.fill("2020-01-01");
  await date.press("Tab");
  await expect(dialog.getByRole("alert")).toHaveText("Choose a time in the future.");
  await expect(dialog.getByRole("button", { name: "Snooze", exact: true })).toBeDisabled();
  await date.fill("2099-03-04");
  await date.press("Tab");
  const time = dialog.getByRole("combobox", { name: "Snooze until time" });
  await time.fill("07:30");
  await time.press("Tab");
  await dialog.getByRole("button", { name: "Snooze", exact: true }).click();
  await expect.poll(async () => (await argsOf(page, "snoozeEmail")).length).toBe(1);
  const [[, , until]] = (await argsOf(page, "snoozeEmail")) as [number, number, number, boolean][];
  const d = new Date(until * 1000);
  expect([d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes()]).toEqual([2099, 3, 4, 7, 30]);
});
