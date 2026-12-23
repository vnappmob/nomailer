/**
 * Card ux-135: files dropped on a message being written are never ignored. A
 * file named like a picture that the shell refuses as one is attached, or the
 * reason is shown, and what the drop's other files reported stays. The stub
 * stands in for the shell's report. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

const CHIP = { id: 7, name: "photo.jpg", contentType: "image/jpeg", size: 43505 };

function emit(page: Page, method: "onPictureDrop" | "onAttachmentDrop" | "onFileDrop", payload: unknown) {
  return page.evaluate(([m, p]) => window.__nomailerStub?.emit(m as "onPictureDrop", p as never), [method, payload] as const);
}

test("a refused picture shows as an attachment", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator(".ProseMirror")).toBeVisible();
  await emit(page, "onPictureDrop", { type: "leave" });
  await emit(page, "onPictureDrop", { type: "attached", attachments: [CHIP], failed: [] });
  await expect(page.getByRole("list", { name: "Attachments" }).getByText("photo.jpg")).toBeVisible();
});

test("every reason of one drop is shown, once", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator(".ProseMirror")).toBeVisible();
  await emit(page, "onAttachmentDrop", { type: "attached", attachments: [], failed: ["big.zip is too large."] });
  for (let i = 0; i < 2; i += 1) {
    await emit(page, "onPictureDrop", { type: "attached", attachments: [], failed: ["photo.jpg is too large."] });
  }
  await expect(page.getByText("big.zip is too large. photo.jpg is too large.", { exact: true })).toBeVisible();
});

test("a message file dropped while composing in the main window is not opened over the draft", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.keyboard.press("Meta+r");
  await expect(page.locator("section.composer")).toBeVisible();
  await emit(page, "onFileDrop", {
    type: "opened",
    file: { token: "t", name: "note.eml", size: 10, message: { subject: "Dropped note" } },
  });
  await page.waitForTimeout(300);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.locator("section.composer")).toBeVisible();
});
