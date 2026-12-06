/**
 * Card ux-92: the composer's behaviour the design already expects. Against the
 * stub bridge with synthetic data: Forward carries the original's attachments,
 * files dropped or pasted into the composer become attachments, and the
 * shortcut for "Select recipients" no longer also toggles a blockquote.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

async function composer(page: Page) {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator("#compose-to")).toBeVisible();
}

test("with the focus in the body, the shortcut opens Select recipients and does not make a quote", async ({ page }) => {
  await composer(page);
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await editor.pressSequentially("Plain text");
  await page.keyboard.press("ControlOrMeta+Shift+B");
  await expect(page.getByRole("dialog", { name: "Select recipients" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor.locator("blockquote")).toHaveCount(0);
});

test("typing > and a space at the start of a line still starts a quote", async ({ page }) => {
  await composer(page);
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await editor.pressSequentially("> quoted");
  await expect(editor.locator("blockquote")).toHaveCount(1);
});

const CHIPS = [
  { id: 1, name: "budget.xlsx", contentType: "application/vnd.ms-excel", size: 12_000 },
  { id: 2, name: "scan.pdf", contentType: "application/pdf", size: 480_000 },
];

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** A forward as the shell makes it: the original's attachments are already chips of the draft. */
async function forwardDraft(page: Page, notice: string | null = null) {
  await page.addInitScript(
    ({ chips, notice }) => {
      window.__nomailerStubOverrides = {
        ...(window.__nomailerStubOverrides ?? {}),
        loadDraft: {
          id: 100,
          accountId: 1,
          identityId: 1,
          to: "",
          cc: "",
          bcc: "",
          subject: "Fwd: Quarterly files",
          bodyHtml: "",
          quote: "<html><body><p>Original text</p></body></html>",
          sending: false,
          notice,
        },
        listDraftAttachments: chips,
        removeAttachment: (_draft: unknown, id: unknown) => chips.filter((c: { id: number }) => c.id !== id),
      };
    },
    { chips: CHIPS, notice },
  );
  await composer(page);
}

test("a forward shows the original's attachments as chips that can be removed", async ({ page }) => {
  await forwardDraft(page);
  const list = page.getByRole("list", { name: "Attachments" });
  await expect(list.getByText("budget.xlsx")).toBeVisible();
  await expect(list.getByText("scan.pdf")).toBeVisible();
  await page.getByRole("button", { name: "More actions for budget.xlsx" }).click();
  await page.getByRole("menuitem", { name: "Remove" }).click();
  await expect(list.getByText("budget.xlsx")).toHaveCount(0);
  await expect(list.getByText("scan.pdf")).toBeVisible();
  expect(await argsOf(page, "removeAttachment")).toEqual([[100, 1]]);
});

test("a forward that could not take every attachment says so when it opens", async ({ page }) => {
  const message = "huge.zip is too large: attachments are limited to 26 MB in total per message and this message would carry 40 MB";
  await forwardDraft(page, message);
  await expect(page.getByText(message)).toBeVisible();
});

test("files other than pictures that the shell attached after a drop appear as chips, and the composer is outlined while they are held over it", async ({ page }) => {
  await composer(page);
  const section = page.locator("section.composer");
  await page.evaluate(() => window.__nomailerStub?.emit("onAttachmentDrop", { type: "over" }));
  await expect(section).toHaveClass(/dropping-files/);
  await page.evaluate(() => window.__nomailerStub?.emit("onAttachmentDrop", { type: "leave" }));
  await expect(section).not.toHaveClass(/dropping-files/);
  await page.evaluate((chips) => window.__nomailerStub?.emit("onAttachmentDrop", { type: "attached", attachments: chips, failed: [] }), CHIPS);
  await expect(page.getByRole("list", { name: "Attachments" }).getByText("scan.pdf")).toBeVisible();
  // A drop whose only file was refused changes no chip and shows the reason.
  await page.evaluate(() =>
    window.__nomailerStub?.emit("onAttachmentDrop", { type: "attached", attachments: [], failed: ["big.bin is too large: attachments are limited to 26 MB in total per message and this message would carry 40 MB."] }),
  );
  await expect(page.getByText("big.bin is too large")).toBeVisible();
  await expect(page.getByRole("list", { name: "Attachments" }).getByText("scan.pdf")).toBeVisible();
});

test("a file dropped in a browser on the header or the body is attached; a picture still goes into the body", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      attachFileData: (_d: unknown, name: unknown) => [{ id: 7, name, contentType: "application/pdf", size: 5 }],
    };
  });
  await composer(page);
  await page.locator("#compose-to").evaluate((el) => {
    const data = new DataTransfer();
    data.items.add(new File([new Uint8Array([1, 2, 3, 4, 5])], "contract.pdf", { type: "application/pdf" }));
    el.dispatchEvent(new DragEvent("dragover", { dataTransfer: data, bubbles: true, cancelable: true }));
    el.dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
  });
  await expect(page.getByRole("list", { name: "Attachments" }).getByText("contract.pdf")).toBeVisible();
  const calls = await argsOf(page, "attachFileData");
  expect(calls).toHaveLength(1);
  expect(calls[0]?.slice(0, 2)).toEqual([100, "contract.pdf"]);
  expect(await argsOf(page, "attachImage")).toHaveLength(0);
});

test("a file pasted from the Finder is attached", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      attachFileData: (_d: unknown, name: unknown) => [{ id: 8, name, contentType: "text/plain", size: 3 }],
    };
  });
  await composer(page);
  await page.locator(".ProseMirror").evaluate((el) => {
    const data = new DataTransfer();
    data.items.add(new File([new Uint8Array([104, 105, 33])], "notes.txt", { type: "text/plain" }));
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await expect(page.getByRole("list", { name: "Attachments" }).getByText("notes.txt")).toBeVisible();
  expect((await argsOf(page, "attachFileData"))[0]?.slice(0, 2)).toEqual([100, "notes.txt"]);
});
