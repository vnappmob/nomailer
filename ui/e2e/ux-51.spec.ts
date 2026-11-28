/**
 * Card ux-51: drags that the desktop shell's file-drop handler used to take
 * (HTML5 drag and drop) run from pointer events: a folder dragged onto
 * another folder (card ux-30), and accounts (rail, folder pane and Settings;
 * those are in `ux-38*.spec.ts` and `ux-47.spec.ts`). The window's file-drop
 * overlay must not appear for any of them.
 */
import { expect, test, type Page } from "@playwright/test";
import { dragWithMouse } from "./helpers";

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

test("a folder dragged onto another folder moves into it; no file-drop overlay", async ({ page }) => {
  await page.goto("/");
  const projects = page.locator("button[data-folder='6']");
  await expect(projects).toBeVisible();
  await dragWithMouse(page, projects, page.locator("button[data-folder='4']"), 10);
  await expect.poll(() => argsOf(page, "moveMailbox")).toEqual([[6, 4]]);
  await expect(page.locator(".drop-target")).toHaveCount(0);
});

test("a folder released over nothing, or cancelled with Escape, moves nothing", async ({ page }) => {
  await page.goto("/");
  const projects = page.locator("button[data-folder='6']");
  const box = (await projects.boundingBox())!;
  await page.mouse.move(box.x + 20, box.y + 10);
  await page.mouse.down();
  await page.mouse.move(box.x + 30, box.y - 30, { steps: 4 });
  await expect(page.locator(".drag-ghost")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
  expect(await argsOf(page, "moveMailbox")).toEqual([]);
});
