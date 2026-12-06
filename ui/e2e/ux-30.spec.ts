/**
 * Card ux-30: pictures dropped from the Finder into the composer's body. In
 * the desktop shell on macOS the window's own drag-and-drop handler takes every
 * drag that enters the window, so the page never sees an HTML5 `drop`; the
 * shell reports the drop through the bridge (`onPictureDrop`) and the composer
 * places the pictures. The stub stands in for that report. All data is
 * synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

const PIXEL_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/** A drop report as the native bridge makes it, aimed at a point of the editor. */
async function reportDrop(page: Page, kind: "dropped" | "over" | "leave", inside = true, type = "image/png") {
  await page.locator(".ProseMirror").evaluate(
    (el, args) => {
      const r = el.getBoundingClientRect();
      const x = args.inside ? r.x + 5 : r.x - 50;
      const y = args.inside ? r.y + 5 : r.y - 50;
      const bytes = Uint8Array.from(atob(args.b64), (c) => c.charCodeAt(0));
      const file = new File([bytes], "dot.png", { type: args.type });
      const payload =
        args.kind === "dropped" ? { type: "dropped", x, y, files: [file] } : args.kind === "over" ? { type: "over", x, y } : { type: "leave" };
      window.__nomailerStub?.emit("onPictureDrop", payload);
    },
    { kind, inside, type, b64: PIXEL_B64 },
  );
}

test("a picture dropped from the Finder goes into the body", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.fill("Before");
  await reportDrop(page, "dropped");
  await expect(editor.locator("img[src]")).toHaveCount(1);
  const attached = await page.evaluate(() => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === "attachImage").length);
  expect(attached).toBe(0);
});

test("the body is outlined while a picture is held over it, and not outside it", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".editor");
  await reportDrop(page, "over");
  await expect(editor).toHaveClass(/dropping/);
  await reportDrop(page, "leave");
  await expect(editor).not.toHaveClass(/dropping/);
  await reportDrop(page, "over", false);
  await expect(editor).not.toHaveClass(/dropping/);
});

test("a picture dropped outside the body is attached instead (card ux-92)", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      attachImage: (_d: unknown, name: unknown) => [{ id: 3, name, contentType: "image/png", size: 68 }],
    };
  });
  await page.goto("/?window=composer&draft=100");
  await reportDrop(page, "over", false);
  await expect(page.locator("section.composer")).toHaveClass(/dropping-files/);
  await reportDrop(page, "dropped", false);
  await expect(page.locator(".ProseMirror img")).toHaveCount(0);
  await expect(page.getByRole("list", { name: "Attachments" }).getByText("dot.png")).toBeVisible();
  await expect(page.locator("section.composer")).not.toHaveClass(/dropping-files/);
});
