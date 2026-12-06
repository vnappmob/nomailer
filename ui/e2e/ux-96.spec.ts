/**
 * Card ux-96: Discard asks first, the Signature menu and attachment preview
 * in the composer (screens `cmp-discard-confirm`, `cmp-signature-menu`,
 * `cmp-attach-preview`, `cmp-attach-picture`). Against the stub bridge with
 * synthetic data.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

async function composer(page: Page) {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator("#compose-to")).toBeVisible();
}

const DIALOG = (page: Page) => page.getByRole("alertdialog", { name: "Discard this draft?" });

// ---- discard ---------------------------------------------------------------

test("D1: an untouched draft is discarded without a question", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: "Discard" }).click();
  await expect.poll(async () => (await argsOf(page, "discardDraft")).length).toBe(1);
  await expect(DIALOG(page)).toHaveCount(0);
});

test("D2: a draft with typed text asks; Esc and the default button keep it, Discard deletes it", async ({ page }) => {
  await composer(page);
  await page.locator(".ProseMirror").click();
  await page.keyboard.type("Plan for Saturday");
  await page.getByRole("button", { name: "Discard" }).click();
  const dialog = DIALOG(page);
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("The message is deleted from Drafts. You can't undo this.");
  // Cancel is the default button, as drawn, and Esc cancels.
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await argsOf(page, "discardDraft")).toEqual([]);
  // Return presses the default button: the dialog closes and the draft stays.
  await page.getByRole("button", { name: "Discard" }).click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(await argsOf(page, "discardDraft")).toEqual([]);
  // Discard in the dialog deletes it.
  await page.getByRole("button", { name: "Discard" }).click();
  await dialog.getByRole("button", { name: "Discard" }).click();
  await expect.poll(async () => (await argsOf(page, "discardDraft")).length).toBe(1);
});

test("D3: a recipient or a subject alone also makes Discard ask", async ({ page }) => {
  await composer(page);
  await page.locator("#compose-subject").fill("Hello");
  await page.getByRole("button", { name: "Discard" }).click();
  await expect(DIALOG(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await page.locator("#compose-subject").fill("");
  await page.getByRole("button", { name: "Discard" }).click();
  await expect(DIALOG(page)).toHaveCount(0);
  await expect.poll(async () => (await argsOf(page, "discardDraft")).length).toBe(1);
});

test("D4: the inline reply discards at once when nothing was typed and asks when something was", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: /^Reply$/ }).first().click();
  const section = page.locator("section.composer");
  await expect(section).toBeVisible();
  await section.getByRole("button", { name: "Discard" }).click();
  await expect(section).toHaveCount(0);
  expect((await argsOf(page, "discardDraft")).length).toBe(1);

  await page.getByRole("button", { name: /^Reply$/ }).first().click();
  await expect(section).toBeVisible();
  await section.locator(".ProseMirror").click();
  await page.keyboard.type("Thanks");
  await section.getByRole("button", { name: "Discard" }).click();
  await expect(DIALOG(page)).toBeVisible();
  expect((await argsOf(page, "discardDraft")).length).toBe(1);
  await DIALOG(page).getByRole("button", { name: "Discard" }).click();
  await expect(section).toHaveCount(0);
  expect((await argsOf(page, "discardDraft")).length).toBe(2);
});

// ---- signature menu -------------------------------------------------------

const SIGS = {
  listIdentities: [
    { id: 1, name: "Pilot", email: "pilot@example.test", htmlSignature: "<p>Sig-Pilot</p>", replySignature: { mode: "own", html: "<p>Sig-Reply</p>" } },
    { id: 2, name: "Harbor Supplies Sales", email: "sales@example.test", htmlSignature: "<p>Sig-Sales</p>", replySignature: null },
  ],
};

async function withSignatures(page: Page) {
  await page.addInitScript((o) => {
    window.__nomailerStubOverrides = o;
  }, SIGS);
  await composer(page);
}

const body = (page: Page) => page.locator(".ProseMirror");

test("S1: the menu lists the sending address's signatures, other addresses, No signature and Signatures…", async ({ page }) => {
  await withSignatures(page);
  await expect(body(page)).toContainText("Sig-Pilot");
  await page.getByRole("button", { name: "Signature", exact: true }).click();
  const menu = page.getByRole("menu", { name: "Signature" });
  await expect(menu).toBeVisible();
  await expect(menu.getByText("pilot@example.test")).toBeVisible();
  await expect(menu.getByRole("menuitemradio", { name: "For new messages" })).toHaveAttribute("aria-checked", "true");
  await expect(menu.getByRole("menuitemradio", { name: "For replies and forwards" })).toHaveAttribute("aria-checked", "false");
  await expect(menu.getByRole("menuitemradio", { name: "Harbor Supplies Sales" })).toBeVisible();
  await expect(menu.getByRole("menuitemradio", { name: "No signature" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Signatures…" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
});

test("S2: picking a signature replaces the one in the body, never adds a second, and None removes it", async ({ page }) => {
  await withSignatures(page);
  await body(page).click();
  await page.keyboard.type("Hello");
  const pick = async (name: string) => {
    await page.getByRole("button", { name: "Signature", exact: true }).click();
    await page.getByRole("menuitemradio", { name }).click();
  };
  await pick("Harbor Supplies Sales");
  await expect(body(page)).toContainText("Sig-Sales");
  await expect(body(page)).not.toContainText("Sig-Pilot");
  await pick("For replies and forwards");
  await expect(body(page)).toContainText("Sig-Reply");
  await expect(body(page)).not.toContainText("Sig-Sales");
  await expect(body(page).getByText("Sig-Reply")).toHaveCount(1);
  await pick("No signature");
  await expect(body(page)).not.toContainText("Sig-");
  await expect(body(page)).toContainText("Hello");
  await pick("For new messages");
  await expect(body(page).getByText("Sig-Pilot")).toHaveCount(1);
  await expect(body(page)).toContainText("Hello");
});

test("S3: a signature the user edited is still replaced", async ({ page }) => {
  await withSignatures(page);
  await body(page).getByText("Sig-Pilot").click();
  for (let i = 0; i < 12; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.type(" edited");
  await expect(body(page)).toContainText("Sig-Pilot edited");
  await page.getByRole("button", { name: "Signature", exact: true }).click();
  await page.getByRole("menuitemradio", { name: "Harbor Supplies Sales" }).click();
  await expect(body(page)).toContainText("Sig-Sales");
  await expect(body(page)).not.toContainText("Sig-Pilot");
});

test("S4: Signatures… opens Settings, Signatures", async ({ page }) => {
  await withSignatures(page);
  await page.getByRole("button", { name: "Signature", exact: true }).click();
  await page.getByRole("menuitem", { name: "Signatures…" }).click();
  expect(await argsOf(page, "openSettings")).toEqual([["signatures"]]);
});

// ---- attachments -----------------------------------------------------------

const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const FILES = [
  { id: 1, name: "notes.txt", contentType: "text/plain", size: 900 },
  { id: 2, name: "loading-bay.png", contentType: "image/png", size: 70 },
  { id: 3, name: "budget.xlsx", contentType: "application/vnd.ms-excel", size: 12_000 },
];

async function withFiles(page: Page) {
  await page.addInitScript(
    ({ files, png }) => {
      let current = files;
      window.__nomailerStubOverrides = {
        listDraftAttachments: () => current,
        draftAttachmentData: (_d: unknown, id: unknown) =>
          Number(id) === 2 ? Uint8Array.from(atob(png), (c) => c.charCodeAt(0)) : new TextEncoder().encode("Plan text line."),
        removeAttachment: (_d: unknown, id: unknown) => {
          current = current.filter((f: { id: number }) => f.id !== id);
          return current;
        },
      };
    },
    { files: FILES, png: PNG },
  );
  await composer(page);
}

test("A1: a click on a chip previews the file; Remove in the viewer drops it; Esc closes", async ({ page }) => {
  await withFiles(page);
  const list = page.getByRole("list", { name: "Attachments" });
  await list.getByRole("button", { name: /^notes\.txt/ }).click();
  await expect(page.getByText("Plan text line.")).toBeVisible();
  expect(await argsOf(page, "draftAttachmentData")).toEqual([[100, 1]]);
  await page.keyboard.press("Escape");
  await expect(page.getByText("Plan text line.")).toHaveCount(0);
  await expect(list.getByText("notes.txt")).toBeVisible();
  await list.getByRole("button", { name: /^notes\.txt/ }).click();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(list.getByText("notes.txt")).toHaveCount(0);
  expect(await argsOf(page, "removeAttachment")).toEqual([[100, 1]]);
});

test("A2: a file that cannot be previewed has Remove only in its menu", async ({ page }) => {
  await withFiles(page);
  await page.getByRole("button", { name: "More actions for budget.xlsx" }).click();
  await expect(page.getByRole("menuitem", { name: "Preview" })).toHaveCount(0);
  await expect(page.getByRole("menuitemradio", { name: "Show in message" })).toHaveCount(0);
  await expect(page.getByRole("menuitem", { name: "Remove" })).toBeVisible();
});

test("A3: Show in message puts the picture in the body and drops the attachment", async ({ page }) => {
  await withFiles(page);
  await page.getByRole("button", { name: "More actions for loading-bay.png" }).click();
  await expect(page.getByRole("menuitemradio", { name: "Attach as file" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Preview" })).toBeVisible();
  await page.getByRole("menuitemradio", { name: "Show in message" }).click();
  const picture = body(page).locator('img[src^="data:"]');
  await expect(picture).toHaveCount(1);
  expect(await picture.getAttribute("src")).toMatch(/^data:image\/png;base64,/);
  await expect(page.getByRole("list", { name: "Attachments" }).getByText("loading-bay.png")).toHaveCount(0);
  expect(await argsOf(page, "removeAttachment")).toEqual([[100, 2]]);
});
