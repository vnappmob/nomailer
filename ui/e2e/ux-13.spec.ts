/**
 * Card ux-13: dragging messages onto a folder, and the context menu on a
 * multiple selection ("Message list" in docs/06-design-system.md).
 *
 * The drags use real mouse events. In the desktop app the shell's own
 * drag-and-drop handler takes every HTML5 drop in the window, so a plain row
 * drag is tracked from pointer events instead (`lib/rowDrag.ts`).
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** Every move or delete the UI asked for; the list shows conversations, so those calls are the conversation ones. */
const MOVES = ["moveEmail", "moveConversation"];
const DELETES = ["deleteEmail", "deleteConversation"];
async function calls(page: Page, methods: string[]) {
  const out: unknown[][] = [];
  for (const m of methods) out.push(...(await argsOf(page, m)));
  return out;
}

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

/** The centre of an element. */
async function centre(page: Page, selector: string) {
  const box = (await page.locator(selector).first().boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** Presses on the row, moves in steps to the folder, and returns before the button is released. */
async function dragRowTo(page: Page, row: string, folder: string) {
  const from = await centre(page, row);
  const to = await centre(page, folder);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 12, from.y + 4, { steps: 3 });
  await page.mouse.move(to.x, to.y, { steps: 12 });
}

const ROW = (i: number) => `button.row >> nth=${i}`;
const PROJECTS = "button[data-folder='6']";

test("drag: one row dropped on a folder moves that message", async ({ page }) => {
  await openInbox(page);
  await dragRowTo(page, ROW(0), PROJECTS);
  await expect(page.locator(PROJECTS)).toHaveClass(/drop/);
  await page.mouse.up();
  await expect.poll(() => calls(page, MOVES)).toEqual([[11, 1, 6]]);
  await expect(page.locator(PROJECTS)).not.toHaveClass(/drop/);
});

test("drag: any row of a selection takes the whole selection, with a count", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await page.locator("button.row").nth(2).click({ modifiers: ["Shift"] });
  await expect(page.getByText("3 selected")).toBeVisible();
  await dragRowTo(page, ROW(1), PROJECTS);
  await expect(page.locator(".drag-ghost")).toHaveText("3 messages");
  await page.mouse.up();
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
  await expect.poll(async () => (await calls(page, MOVES)).length).toBe(3);
  const moved = await calls(page, MOVES);
  expect(moved.map((a) => a[2])).toEqual([6, 6, 6]);
  expect(new Set(moved.map((a) => a[0])).size).toBe(3);
});

test("drag: a row outside the selection drags alone", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await page.locator("button.row").nth(1).click({ modifiers: ["Shift"] });
  const third = Number((await page.locator("button.row").nth(2).getAttribute("id"))!.replace("row-", ""));
  await dragRowTo(page, ROW(2), PROJECTS);
  await expect(page.locator(".drag-ghost")).not.toContainText("messages");
  await page.mouse.up();
  await expect.poll(() => calls(page, MOVES)).toEqual([[third, 1, 6]]);
});

test("drag: the current folder, and a release over nothing, move nothing", async ({ page }) => {
  await openInbox(page);
  await dragRowTo(page, ROW(0), "button[data-folder='1']");
  await expect(page.locator("button[data-folder='1']")).not.toHaveClass(/drop/);
  await page.mouse.up();
  await dragRowTo(page, ROW(0), "footer.status");
  await page.mouse.up();
  expect(await calls(page, MOVES)).toEqual([]);
  // The release did not click the row either: nothing opened that was not open.
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
});

test("drag: a short press and release is still a click", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").nth(1).click();
  await expect(page.locator("button.row").nth(1)).toHaveClass(/active/);
  expect(await calls(page, MOVES)).toEqual([]);
});

test("drag: Escape cancels the drag", async ({ page }) => {
  await openInbox(page);
  await dragRowTo(page, ROW(0), PROJECTS);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  expect(await calls(page, MOVES)).toEqual([]);
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
});

async function selectThree(page: Page) {
  await page.locator("button.row").first().click();
  await page.locator("button.row").nth(2).click({ modifiers: ["Shift"] });
  await expect(page.getByText("3 selected")).toBeVisible();
}

test("context menu: on a row of a selection it acts on all selected messages", async ({ page }) => {
  await openInbox(page);
  await selectThree(page);
  await page.locator("button.row").nth(1).click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await expect(menu).toBeVisible();
  const labels = (await menu.getByRole("menuitem").allInnerTexts()).map((t) => t.split("\n")[0]);
  // Items that make sense for one message only are left out.
  for (const name of ["Reply", "Reply all", "Forward", "Open in new window", "Save as .eml…", "Create rule…"]) {
    expect(labels).not.toContain(name);
  }
  expect(labels.filter((l) => /^Mark as (read|unread)$/.test(l))).toHaveLength(1);
  expect(labels.filter((l) => /^(Flag|Clear flag)$/.test(l))).toHaveLength(1);
  for (const name of ["Follow up", "Categorize", "Mute conversations", "Move to", "Archive", "Delete"]) {
    expect(labels).toContain(name);
  }
  await menu.getByRole("menuitem").filter({ hasText: /^(Flag|Clear flag)/ }).click();
  await expect.poll(async () => (await calls(page, ["setFlagged", "setConversationFlagged"])).length).toBe(3);
  // The selection is still there.
  await expect(page.getByText("3 selected")).toBeVisible();
});

test("context menu: Delete and Move to on a selection reach every message", async ({ page }) => {
  await openInbox(page);
  await selectThree(page);
  await page.locator("button.row").nth(0).click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Move to/ }).click();
  await page.getByRole("menuitem", { name: "Projects" }).click();
  await expect.poll(async () => (await calls(page, MOVES)).length).toBe(3);
  expect((await calls(page, MOVES)).map((a) => a[2])).toEqual([6, 6, 6]);
});

test("context menu: Delete on a selection deletes every selected message", async ({ page }) => {
  await openInbox(page);
  await selectThree(page);
  await page.locator("button.row").nth(2).click({ button: "right" });
  await page.getByRole("menuitem").filter({ hasText: "Delete" }).click();
  await expect.poll(async () => (await calls(page, DELETES)).length).toBe(3);
});

test("context menu: on a row outside the selection the selection becomes that row", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await page.locator("button.row").nth(1).click({ modifiers: ["Shift"] });
  await expect(page.getByText("2 selected")).toBeVisible();
  await page.locator("button.row").nth(2).click({ button: "right" });
  await expect(page.getByText("2 selected")).toHaveCount(0);
  const menu = page.getByRole("menu", { name: "Message actions" });
  expect((await menu.getByRole("menuitem").allInnerTexts()).map((t) => t.split("\n")[0])).toContain("Reply");
  await expect(page.locator("button.row").nth(2)).toHaveClass(/active/);
});
