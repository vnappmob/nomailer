/**
 * Card p4-18, mail rendering fidelity, against the stub bridge: pictures the
 * body shows leave the attachment list, a scoped style block renders in the
 * sandboxed frame, and the composer places pictures in the body and formats
 * text, paragraphs and tables. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";
import { expectMessageSandbox } from "./sandbox";

interface Recorded {
  method: string;
  args: unknown[];
}

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const PIXEL_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/** The last body the composer saved. */
async function savedBody(page: Page): Promise<string> {
  const saves = await argsOf(page, "saveDraft");
  const last = saves[saves.length - 1]?.[1] as { bodyHtml?: string } | undefined;
  return last?.bodyHtml ?? "";
}

test("reader: pictures shown in the body are listed only when asked for", async ({ page }) => {
  await page.addInitScript((pixel) => {
    // The shape the core produces: a scoped style block and a wrapper.
    const doc =
      "<!doctype html><html><head><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\"></head><body>" +
      "<style>.nm-mail .note{color:rgb(0, 51, 102)}</style><div class=\"nm-mail\">" +
      `<p class="note">Styled</p><img alt="logo" src="data:image/png;base64,${pixel}"></div></body></html>`;
    window.__nomailerStubOverrides = {
      loadMessage: (id: unknown) => ({
        id: Number(id),
        subject: "Newsletter",
        from: [{ name: "Avery Example", email: "avery@example.test" }],
        to: [{ name: null, email: "pilot@example.test" }],
        cc: [],
        date: Math.floor(Date.now() / 1000),
        html: doc,
        text: null,
        blockedRemote: 0,
        remotePolicy: "block",
        attachments: [
          { index: 0, name: "logo.png", contentType: "image/png", size: 68, inline: true, shownInBody: true },
          { index: 1, name: "report.pdf", contentType: "application/pdf", size: 1200, inline: false, shownInBody: false },
        ],
      }),
    };
  }, PIXEL_B64);
  await page.goto("/");
  await page.locator("button.row").first().click();
  const list = page.getByRole("list", { name: "Attachments" });
  await expect(list.getByText("report.pdf")).toBeVisible();
  await expect(list.getByText("logo.png")).toHaveCount(0);
  const toggle = list.getByRole("button", { name: "1 picture in the message" });
  await toggle.click();
  await expect(list.getByText("logo.png")).toBeVisible();
  await list.getByRole("button", { name: "Hide pictures in the message" }).click();
  await expect(list.getByText("logo.png")).toHaveCount(0);

  // The style block applies inside the frame, which still runs no script.
  const frame = page.locator("article.reader iframe.body");
  await expectMessageSandbox(frame);
  const body = page.frameLocator("article.reader iframe.body");
  await expect(body.locator("p.note")).toHaveCSS("color", "rgb(0, 51, 102)");
  await expect(body.locator("img")).toHaveJSProperty("naturalWidth", 1);
});

test("composer: a pasted picture goes into the body, not the attachments", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await editor.evaluate((el, b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const data = new DataTransfer();
    data.items.add(new File([bytes], "image.png", { type: "image/png" }));
    // A plain event with the data attached: Firefox drops the files of a
    // DataTransfer handed to a synthetic ClipboardEvent (a test artefact).
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: data });
    el.dispatchEvent(paste);
  }, PIXEL_B64);
  await expect(editor.locator("img[src]")).toHaveAttribute("src", `data:image/png;base64,${PIXEL_B64}`);
  expect(await argsOf(page, "attachImage")).toHaveLength(0);
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain("data:image/png;base64,");
});

test("composer: a dropped picture goes into the body where it was dropped", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.fill("Before");
  await editor.evaluate((el, b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const data = new DataTransfer();
    data.items.add(new File([bytes], "dot.png", { type: "image/png" }));
    const r = el.getBoundingClientRect();
    for (const type of ["dragenter", "dragover", "drop"]) {
      el.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data, clientX: r.x + 5, clientY: r.y + 5 }));
    }
  }, PIXEL_B64);
  await expect(editor.locator("img[src]")).toHaveCount(1);
  expect(await argsOf(page, "attachImage")).toHaveLength(0);
});

test("composer: a picture over the body's limit is attached instead", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await editor.evaluate((el, b64) => {
    const head = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const bytes = new Uint8Array(5 * 1024 * 1024 + 10);
    bytes.set(head);
    const data = new DataTransfer();
    data.items.add(new File([bytes], "big.png", { type: "image/png" }));
    // A plain event with the data attached: Firefox drops the files of a
    // DataTransfer handed to a synthetic ClipboardEvent (a test artefact).
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: data });
    el.dispatchEvent(paste);
  }, PIXEL_B64);
  await expect.poll(async () => (await argsOf(page, "attachImage")).length).toBe(1);
  await expect(editor.locator("img[src]")).toHaveCount(0);
  await expect(page.getByText(/too large to place in the message, so it was attached instead/)).toBeVisible();
});

test("composer: a JPEG XL picture named .jpg is attached, not placed in the body (ux-139)", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await editor.evaluate((el) => {
    const data = new DataTransfer();
    data.items.add(new File([new Uint8Array([0xff, 0x0a, 0x78, 0x00])], "photo.jpg", { type: "image/jpeg" }));
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: data });
    el.dispatchEvent(paste);
  });
  await expect.poll(async () => (await argsOf(page, "attachImage")).length).toBe(1);
  await expect(editor.locator("img[src]")).toHaveCount(0);
  await expect(page.getByText(/photo\.jpg is in a format many mail programs cannot open, so it was attached instead/)).toBeVisible();
});

test("composer: font, size, colours, alignment and indent reach the saved body", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const toolbar = page.getByRole("toolbar", { name: "Formatting" });
  for (const name of [
    "Bold", "Italic", "Underline", "Text colour", "Highlight", "Bulleted list", "Numbered list",
    "Align", "Insert link", "Insert a picture", "Insert a table",
  ]) {
    await expect(toolbar.getByRole("button", { name, exact: true })).toBeVisible();
  }
  const editor = page.locator(".ProseMirror");
  await editor.fill("Formatted text");
  await editor.press(process.platform === "darwin" ? "Meta+a" : "Control+a");
  await toolbar.getByRole("combobox", { name: "Font", exact: true }).selectOption({ label: "Georgia" });
  // Sizes are points since card ux-94.
  await toolbar.getByRole("combobox", { name: "Font size" }).selectOption({ label: "14" });
  await toolbar.getByRole("button", { name: "Highlight" }).click();
  await toolbar.getByRole("button", { name: "Yellow", exact: true }).click();
  await toolbar.getByRole("button", { name: "Text colour" }).click();
  await toolbar.getByRole("button", { name: "Dark red", exact: true }).click();
  // Alignment is in Align's menu and indent in More since card ux-94.
  await toolbar.getByRole("button", { name: "Align" }).click();
  await page.getByRole("menuitemradio", { name: "Center" }).click();
  await toolbar.getByRole("button", { name: "Align" }).click();
  await expect(page.getByRole("menuitemradio", { name: "Center" })).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  for (let i = 0; i < 2; i++) {
    await toolbar.getByRole("button", { name: "More formatting" }).click();
    await page.getByRole("menuitem", { name: "Increase indent" }).click();
  }
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain("margin-left: 80px");
  const body = await savedBody(page);
  expect(body).toContain("text-align: center");
  expect(body).toContain("font-family: Georgia, serif");
  expect(body).toContain("font-size: 14pt");
  // The browser writes colours as rgb(), which the core also keeps.
  expect(body).toContain("color: rgb(192, 0, 0)");
  expect(body).toContain("background-color: rgb(255, 255, 0)");
  await toolbar.getByRole("button", { name: "More formatting" }).click();
  await page.getByRole("menuitem", { name: "Decrease indent" }).click();
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain("margin-left: 40px");
});

test("composer: a table is inserted, grown and saved with borders", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const toolbar = page.getByRole("toolbar", { name: "Formatting" });
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await toolbar.getByRole("button", { name: "Insert a table" }).click();
  await expect(editor.locator("table th")).toHaveCount(3);
  await expect(editor.locator("table tr")).toHaveCount(3);
  await page.keyboard.type("Time");
  // The table commands are in the Table menu since card ux-94.
  await toolbar.getByRole("button", { name: "Table", exact: true }).click();
  await page.getByRole("menuitem", { name: "Insert row below" }).click();
  await expect(editor.locator("table tr")).toHaveCount(4);
  await toolbar.getByRole("button", { name: "Table", exact: true }).click();
  await page.getByRole("menuitem", { name: "Insert column right" }).click();
  await expect(editor.locator("table th")).toHaveCount(4);
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain("<table");
  const body = await savedBody(page);
  expect(body).toMatch(/<table[^>]*border="1"/);
  expect(body).toMatch(/<table[^>]*cellpadding="6"/);
  expect(body).toContain("border-collapse: collapse");
  expect(body).toContain("Time");
  await toolbar.getByRole("button", { name: "Table", exact: true }).click();
  await page.getByRole("menuitem", { name: "Delete table" }).click();
  await expect(editor.locator("table")).toHaveCount(0);
});
