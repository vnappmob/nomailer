/**
 * Signatures with HTML and pictures (card p2-sig-01) against the stub bridge:
 * the editor in Settings (formatting, colour, a picture from a file, the
 * reply signature, the size limit, importing an Outlook signature file) and
 * the composer (new message, reply, From change). The core's sanitizing and
 * the inline parts of the sent message are covered by Rust tests.
 */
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

/** A one-pixel PNG. */
const PIXEL_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const PIXEL = `data:image/png;base64,${PIXEL_B64}`;
const png = (name: string, size?: number) => {
  const buffer = Buffer.from(PIXEL_B64, "base64");
  return { name, mimeType: "image/png", buffer: size ? Buffer.concat([buffer, Buffer.alloc(size)]) : buffer };
};

async function openEditor(page: Page) {
  await page.goto("/?window=settings#signatures");
  await page.getByRole("button", { name: "Edit signatures…" }).click();
  const dialog = page.getByRole("dialog", { name: "Signatures" });
  await expect(dialog).toBeVisible();
  return dialog;
}

test("a signature with formatting, a colour and a picture, and its own reply signature", async ({ page }) => {
  const dialog = await openEditor(page);
  const editor = dialog.locator(".ProseMirror");
  await editor.click();
  await page.keyboard.type("Minh Tran");
  await page.keyboard.press("Shift+Home");
  await dialog.getByRole("button", { name: "Bold" }).click();
  await expect(dialog.getByRole("button", { name: "Bold" })).toHaveAttribute("aria-pressed", "true");
  await dialog.getByRole("button", { name: "Text colour" }).click();
  await dialog.getByRole("button", { name: "Dark red" }).click();
  await dialog.getByLabel("Font size").selectOption({ label: "Large" });
  await editor.locator("p").first().click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await dialog.getByTestId("signature-picture-input").setInputFiles(png("logo.png"));
  await expect(editor.locator("img[src]")).toHaveAttribute("src", PIXEL);
  await expect(editor.locator("img[src]")).toHaveAttribute("alt", "logo");

  await dialog.getByRole("radio", { name: "For replies and forwards" }).click();
  await expect(dialog.getByRole("toolbar", { name: "Formatting" })).toBeHidden();
  await dialog.getByLabel("Replies and forwards get").selectOption("own");
  await expect(editor).toHaveText("");
  await editor.click();
  await page.keyboard.type("Short");
  // The new-message signature is still there when its tab comes back.
  await dialog.getByRole("radio", { name: "For new messages" }).click();
  await expect(editor.locator("img[src]")).toHaveCount(1);
  await dialog.getByRole("button", { name: "OK", exact: true }).click();
  await expect(dialog).toBeHidden();

  await expect.poll(() => argsOf(page, "setSignature")).toHaveLength(1);
  const [[accountId, identityId, html, reply]] = (await argsOf(page, "setSignature")) as [
    number,
    number,
    string,
    { mode: string; html: string },
  ][];
  expect([accountId, identityId]).toEqual([1, 1]);
  expect(html).toContain("<strong>");
  expect(html).toMatch(/<span style="color: rgb\(192, 0, 0\); font-size: 14pt;?">/);
  expect(html).toContain(`<img src="${PIXEL}" alt="logo">`);
  expect(reply).toEqual({ mode: "own", html: "<p>Short</p>" });
  await expect(page.getByText("Signature set; own signature for replies")).toBeVisible();
});

test("a picture over the size limit is refused with a reason", async ({ page }) => {
  const dialog = await openEditor(page);
  await dialog.locator(".ProseMirror").click();
  await dialog.getByTestId("signature-picture-input").setInputFiles(png("huge.png", 300 * 1024));
  await expect(dialog.getByRole("alert")).toHaveText(/at most 256 KB.*Use a smaller picture/);
  await expect(dialog.locator(".ProseMirror img[src]")).toHaveCount(0);
});

test("pasting a picture into the signature inserts it", async ({ page }) => {
  const dialog = await openEditor(page);
  const editor = dialog.locator(".ProseMirror");
  await editor.click();
  await editor.evaluate((el, b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const data = new DataTransfer();
    data.items.add(new File([bytes], "pasted.png", { type: "image/png" }));
    // A plain event with the data attached: Firefox drops the files of a
    // DataTransfer handed to a synthetic ClipboardEvent (a test artefact).
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: data });
    el.dispatchEvent(paste);
  }, PIXEL_B64);
  await expect(editor.locator("img[src]")).toHaveAttribute("src", PIXEL);
  // Not an attachment: nothing went to a draft.
  expect(await argsOf(page, "attachImage")).toHaveLength(0);
});

test("an Outlook signature file is imported with its pictures and nothing is fetched", async ({ page }) => {
  const fetched: string[] = [];
  page.on("request", (r) => {
    if (r.url().includes("tracker.example.test")) fetched.push(r.url());
  });
  const dialog = await openEditor(page);
  const file = `<html><head><meta http-equiv=Content-Type content="text/html; charset=windows-1252"></head>
<body><p class=MsoNormal><b><span style='color:#C00000'>Minh Tran</span></b></p>
<p><img width=1 height=1 src="Full_files/image001.png" alt="Harbor Supplies">
<img src="https://tracker.example.test/pixel.gif"></p></body></html>`;
  await dialog.getByTestId("signature-import-input").setInputFiles([
    { name: "Full.htm", mimeType: "text/html", buffer: Buffer.from(file, "latin1") },
    png("image001.png"),
  ]);
  const editor = dialog.locator(".ProseMirror");
  await expect(editor).toContainText("Minh Tran");
  await expect(editor.locator("img[src]")).toHaveCount(1);
  await expect(editor.locator("img[src]")).toHaveAttribute("alt", "Harbor Supplies");
  await expect(dialog.getByRole("status")).toHaveText(/1 picture from the web left out/);
  expect(fetched).toEqual([]);
});

/** Identities with a picture signature for new messages and a short one for replies. */
async function withSignatures(page: Page) {
  await page.addInitScript(
    ([pixel]) => {
      window.__nomailerStubOverrides = {
        listIdentities: [
          {
            id: 1,
            name: "Pilot",
            email: "pilot@example.test",
            htmlSignature: `<p>Full<br><img src="${pixel}" alt="Logo"> <a href="https://example.test/">example.test</a></p>`,
            replySignature: { mode: "own", html: "<p>Short</p>" },
          },
          {
            id: 2,
            name: "Sales",
            email: "sales@example.test",
            htmlSignature: '<p><span style="color: rgb(0, 112, 192)">Sales team</span></p>',
            replySignature: null,
          },
        ],
      };
    },
    [PIXEL],
  );
}

test("a new message gets the picture signature and swaps it when From changes", async ({ page }) => {
  await withSignatures(page);
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await expect(editor.locator("img[src]")).toHaveAttribute("src", PIXEL);
  await expect(editor).toContainText("Full");
  await page.locator("#compose-from").selectOption({ label: "Sales <sales@example.test>" });
  await expect(editor.locator("img[src]")).toHaveCount(0);
  await expect(editor.locator('span[style*="color"]')).toHaveText("Sales team");
});

test("a reply gets the identity's reply signature above the quote", async ({ page }) => {
  await withSignatures(page);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: /^Reply$/ }).first().click();
  const editor = page.locator(".ProseMirror");
  await expect(editor).toContainText("Short");
  await expect(editor).not.toContainText("Full");
  await expect(editor.locator("img[src]")).toHaveCount(0);
});

test("a signature with a link opens in the editor and the composer (no tab-stop loop)", async ({ page }) => {
  await withSignatures(page);
  await page.goto("/?window=settings#signatures");
  await page.getByRole("button", { name: "Edit signatures…" }).click();
  const dialog = page.getByRole("dialog", { name: "Signatures" });
  await expect(dialog.locator(".ProseMirror a")).toHaveText("example.test");
  // Links inside the editor are not given a tab stop: they are text there.
  await expect(dialog.locator(".ProseMirror a")).not.toHaveAttribute("tabindex", /.*/);
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator(".ProseMirror a")).toHaveText("example.test");
});
