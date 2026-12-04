/**
 * Attachments in the conversation view: each open message shows the same
 * attachment row as the reading pane, between its header and its body, and
 * every action reaches the bridge with that message's id. Synthetic data from
 * the stub bridge (`__nomailerStubConversation.attachments`).
 */
import { expect, test, type Page } from "@playwright/test";
/** The arguments of each call of one bridge method. */
const calls = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const FIRST = 9001;

/** A three-message conversation; the first and the last carry files. */
async function openConversation(page: Page, attachments: Record<number, string[]>) {
  await page.addInitScript((a) => {
    window.__nomailerStubConversation = { size: 3, unread: [], attachments: a };
  }, attachments);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.locator(".thread")).toBeVisible();
  await expect(page.locator(".thread .card.open")).toHaveCount(3);
}

const card = (page: Page, position: number) => page.locator(".thread > .card").nth(position);

test("an open message lists its files between the header and the body", async ({ page }) => {
  await openConversation(page, { 0: ["plan.txt", "chart.txt"], 2: ["minutes.txt"] });
  await expect(card(page, 0).getByRole("list", { name: "Attachments" }).getByRole("listitem")).toHaveCount(3); // two chips and Save all…
  await expect(card(page, 0).getByTitle("Open plan.txt")).toBeVisible();
  await expect(card(page, 0).getByTitle("Open chart.txt")).toBeVisible();
  await expect(card(page, 1).getByRole("list", { name: "Attachments" })).toHaveCount(0);
  await expect(card(page, 2).getByTitle("Open minutes.txt")).toBeVisible();
  // Header, then the row, then the body.
  const order = await card(page, 0).evaluate((c) => {
    const row = c.querySelector(".attachments")!;
    const body = c.querySelector(".body")!;
    return !!(row.compareDocumentPosition(body) & Node.DOCUMENT_POSITION_FOLLOWING);
  });
  expect(order).toBe(true);
});

test("Open and Save reach the bridge with the message they belong to", async ({ page }) => {
  await openConversation(page, { 0: ["plan.txt"], 2: ["minutes.txt"] });
  await card(page, 2).getByTitle("Open minutes.txt").click();
  await expect.poll(async () => (await calls(page, "saveAttachment")).length).toBe(1);
  expect((await calls(page, "saveAttachment"))[0]).toEqual([FIRST + 2, 0, true]);
  await expect(card(page, 2).getByRole("status").filter({ hasText: "Opened" })).toBeVisible();
  // The other message's row has no status.
  await expect(card(page, 0).getByRole("status")).toHaveCount(0);

  await card(page, 0).getByRole("button", { name: "More actions for plan.txt" }).click();
  await page.getByRole("menuitem", { name: "Save…" }).click();
  await expect.poll(async () => (await calls(page, "saveAttachment")).length).toBe(2);
  expect((await calls(page, "saveAttachment"))[1]).toEqual([FIRST, 0, false]);
});

test("Preview loads the file of the message it was opened from", async ({ page }) => {
  await openConversation(page, { 0: ["plan.txt"], 2: ["minutes.txt"] });
  await card(page, 2).getByRole("button", { name: "More actions for minutes.txt" }).click();
  await page.getByRole("menuitem", { name: "Preview" }).click();
  await expect.poll(async () => (await calls(page, "attachmentData")).length).toBe(1);
  expect((await calls(page, "attachmentData"))[0]).toEqual([FIRST + 2, 0]);
  await expect(page.getByRole("dialog")).toContainText("minutes.txt");
});

test("Save all… appears with two files and saves those of its own message", async ({ page }) => {
  await openConversation(page, { 0: ["plan.txt", "chart.txt"], 2: ["minutes.txt"] });
  await expect(card(page, 2).getByRole("button", { name: "Save all…" })).toHaveCount(0);
  await card(page, 0).getByRole("button", { name: "Save all…" }).click();
  await expect.poll(async () => (await calls(page, "saveAllAttachments")).length).toBe(1);
  expect((await calls(page, "saveAllAttachments"))[0]).toEqual([FIRST, [0, 1]]);
});

test("two messages with files keep their rows apart", async ({ page }) => {
  await openConversation(page, { 0: ["a.txt", "b.txt"], 1: ["c.txt"], 2: ["d.txt", "e.txt"] });
  await card(page, 2).getByRole("button", { name: "Save all…" }).click();
  await expect.poll(async () => (await calls(page, "saveAllAttachments")).length).toBe(1);
  expect((await calls(page, "saveAllAttachments"))[0]).toEqual([FIRST + 2, [0, 1]]);
  await card(page, 1).getByTitle("Open c.txt").click();
  await expect.poll(async () => (await calls(page, "saveAttachment")).length).toBe(1);
  expect((await calls(page, "saveAttachment"))[0]).toEqual([FIRST + 1, 0, true]);
});

test("a collapsed message shows no files", async ({ page }) => {
  await openConversation(page, { 0: ["plan.txt"], 2: ["minutes.txt"] });
  await page.getByRole("button", { name: "Collapse all" }).click();
  await expect(page.locator(".thread .card.open")).toHaveCount(0);
  await expect(page.locator(".thread .attachments")).toHaveCount(0);
  await expect(page.getByTitle("Open plan.txt")).toHaveCount(0);
});
