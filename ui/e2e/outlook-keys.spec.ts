/**
 * Cards ux-16, ux-17, ux-23 and ux-24: the Outlook keyboard batch ("Keyboard"
 * in docs/06-design-system.md, the table in `ui/src/lib/shortcuts.ts`).
 *
 * Every test runs twice, with `navigator.platform` set to a Mac and to
 * Windows before the app loads, so the app picks that platform's table; the
 * keys pressed use the platform's modifier (Meta or Control).
 */
import { expect, test, type Page } from "@playwright/test";
import { lastPrevented, watchDefaults } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const PLATFORMS = [
  { name: "macOS", platform: "MacIntel", mod: "Meta", mac: true },
  { name: "Windows", platform: "Win32", mod: "Control", mac: false },
] as const;

const ROWS = "button.row";
const summary = (page: Page) => page.locator(".summary");

for (const p of PLATFORMS) {
  test.describe(p.name, () => {
    test.beforeEach(async ({ page }) => {
      await page.addInitScript((platform) => {
        Object.defineProperty(Navigator.prototype, "platform", { get: () => platform, configurable: true });
      }, p.platform);
      await watchDefaults(page);
    });

    async function openInbox(page: Page) {
      await page.goto("/");
      await expect(page.locator(ROWS).first()).toBeVisible();
      expect(await page.evaluate(() => navigator.platform)).toBe(p.platform);
    }

    // ---- ux-16 --------------------------------------------------------------

    test("ux-16: Cmd/Ctrl+A in the list selects every row; in a text field it selects text", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press(`${p.mod}+a`);
      await expect(page.getByText("3 selected")).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(summary(page)).toHaveCount(0);

      // In a text field the key is left to the field. (Ctrl+A in WebKit on a
      // Mac host moves to the start of the line, so the text selection itself
      // is checked only for Cmd+A; for Ctrl+A the app must not take the key.)
      const search = page.getByRole("searchbox", { name: "Search mail, calendar and contacts" });
      await search.fill("abc");
      await search.press(`${p.mod}+a`);
      if (p.mac) expect(await search.evaluate((e: HTMLInputElement) => [e.selectionStart, e.selectionEnd])).toEqual([0, 3]);
      expect(await lastPrevented(page, "keydown")).toBe(false);
      await expect(page.getByText(/\d selected/)).toHaveCount(0);
    });

    test("ux-16: Shift+Down and Shift+Up extend the selection; a plain arrow ends it", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press("Shift+ArrowDown");
      await expect(page.getByText("2 selected")).toBeVisible();
      await page.keyboard.press("Shift+ArrowDown");
      await expect(page.getByText("3 selected")).toBeVisible();
      await page.keyboard.press("Shift+ArrowUp");
      await expect(page.getByText("2 selected")).toBeVisible();
      await page.keyboard.press("ArrowDown");
      await expect(summary(page)).toHaveCount(0);
    });

    test("ux-16: Shift+Down extends a Shift-click selection from its anchor", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.locator(ROWS).nth(1).click({ modifiers: ["Shift"] });
      await expect(page.getByText("2 selected")).toBeVisible();
      await page.keyboard.press("Shift+ArrowDown");
      await expect(page.getByText("3 selected")).toBeVisible();
    });

    // ---- ux-17 --------------------------------------------------------------

    test("ux-17: Cmd/Ctrl+Z undoes a delete after the notice was dismissed", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press("Delete");
      await expect.poll(() => argsOf(page, "deleteConversation")).toEqual([[11, 1]]);
      await page.getByRole("button", { name: "Dismiss" }).click();
      await page.locator(ROWS).first().focus();
      await page.keyboard.press(`${p.mod}+z`);
      await expect.poll(() => argsOf(page, "moveConversation")).toEqual([[11, 5, 1]]);
      await expect(page.getByText(/^Undone: /)).toBeVisible();
      // Only once.
      await page.keyboard.press(`${p.mod}+z`);
      await expect(page.getByText("Nothing to undo")).toBeVisible();
      expect(await argsOf(page, "moveConversation")).toHaveLength(1);
    });

    test("ux-17: Cmd/Ctrl+Z undoes a flag and a read change", async ({ page }) => {
      await openInbox(page);
      // Flag from the row's quick action.
      const first = page.locator(ROWS).first();
      await first.hover();
      await page.locator(".quick button[aria-label='Flag']").first().click();
      await expect.poll(() => argsOf(page, "setConversationFlagged")).toEqual([[11, 1, true]]);
      await first.focus();
      await page.keyboard.press(`${p.mod}+z`);
      await expect.poll(() => argsOf(page, "setConversationFlagged")).toEqual([
        [11, 1, true],
        [11, 1, false],
      ]);
      // Mark the read second row unread, then undo.
      await page.locator(ROWS).nth(1).click();
      await page.keyboard.press(`${p.mod}+u`);
      await expect.poll(async () => (await argsOf(page, "setRead")).filter((a) => a[0] === 12)).toEqual([[12, false]]);
      await page.keyboard.press(`${p.mod}+z`);
      await expect.poll(async () => (await argsOf(page, "setRead")).filter((a) => a[0] === 12)).toEqual([
        [12, false],
        [12, true],
      ]);
    });

    test("ux-17: Cmd/Ctrl+Z in a text field is text undo, not mail undo", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press("Delete");
      await expect.poll(() => argsOf(page, "deleteConversation")).toHaveLength(1);
      const search = page.getByRole("searchbox", { name: "Search mail, calendar and contacts" });
      await search.focus();
      await search.press(`${p.mod}+z`);
      await page.waitForTimeout(200);
      expect(await argsOf(page, "moveConversation")).toEqual([]);
    });

    // ---- ux-23 --------------------------------------------------------------

    test("ux-23: Shift+Delete asks before deleting permanently (Windows only)", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press("Shift+Delete");
      const confirm = page.getByRole("alertdialog", { name: "Delete permanently" });
      if (p.mac) {
        await page.waitForTimeout(200);
        await expect(confirm).toHaveCount(0);
        expect(await argsOf(page, "deleteConversation")).toEqual([]);
        return;
      }
      await expect(confirm).toBeVisible();
      expect(await argsOf(page, "deleteConversation")).toEqual([]);
      await confirm.getByRole("button", { name: "Delete permanently" }).click();
      await expect.poll(() => argsOf(page, "destroyEmail")).toEqual([[11]]);
    });

    test("ux-23: Ctrl+Shift+G opens the custom follow-up (Windows only)", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press(`${p.mod}+Shift+G`);
      const dialog = page.getByRole("dialog", { name: "Custom follow-up" });
      if (p.mac) {
        await page.waitForTimeout(200);
        await expect(dialog).toHaveCount(0);
        return;
      }
      await expect(dialog).toBeVisible();
    });

    test("ux-23: Ctrl+Y goes to a folder; Ctrl+Shift+I back to the Inbox (Windows only)", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press(`${p.mod}+y`);
      const dialog = page.getByRole("dialog", { name: "Go to folder" });
      if (p.mac) {
        await page.waitForTimeout(200);
        await expect(dialog).toHaveCount(0);
        return;
      }
      await expect(dialog).toBeVisible();
      await expect(dialog.getByRole("button", { name: "New folder…" })).toHaveCount(0);
      await page.keyboard.type("Proj");
      await page.keyboard.press("Enter");
      await expect(dialog).toHaveCount(0);
      await expect.poll(async () => (await argsOf(page, "listConversations")).at(-1)?.[0]).toBe(6);
      await expect(page.locator("button[data-folder='6']")).toBeFocused();
      await page.keyboard.press(`${p.mod}+Shift+I`);
      await expect.poll(async () => (await argsOf(page, "listConversations")).at(-1)?.[0]).toBe(1);
      await expect(page.locator(ROWS).first()).toBeVisible();
    });

    test("ux-23: Ctrl+. and Ctrl+, open the next and previous message (Windows only)", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await expect.poll(async () => (await argsOf(page, "loadMessage")).at(-1)?.[0]).toBe(11);
      await page.keyboard.press(`${p.mod}+.`);
      if (p.mac) {
        await page.waitForTimeout(200);
        expect((await argsOf(page, "loadMessage")).at(-1)?.[0]).toBe(11);
        // Cmd+, is still Settings on macOS.
        return;
      }
      await expect.poll(async () => (await argsOf(page, "loadMessage")).at(-1)?.[0]).toBe(12);
      await page.keyboard.press(`${p.mod}+,`);
      await expect.poll(async () => (await argsOf(page, "loadMessage")).at(-1)?.[0]).toBe(11);
    });

    test("ux-23: F3 focuses search (Windows only)", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.keyboard.press("F3");
      const search = page.getByRole("searchbox", { name: "Search mail, calendar and contacts" });
      if (p.mac) await expect(search).not.toBeFocused();
      else await expect(search).toBeFocused();
    });

    // ---- ux-24 --------------------------------------------------------------

    test("ux-24: in the composer window Cmd/Ctrl+S saves the draft and Escape closes it", async ({ page }) => {
      await page.goto("/?window=composer&draft=100");
      await page.locator("#compose-subject").fill("Quarterly numbers");
      await page.locator("#compose-subject").press(`${p.mod}+s`);
      await expect.poll(async () => (await argsOf(page, "saveDraft")).length).toBe(1);
      await expect(page.locator(".status")).toContainText("Draft saved");
      // Nothing new to save: Cmd/Ctrl+S still says the draft is saved.
      await page.locator("#compose-subject").press(`${p.mod}+s`);
      await page.waitForTimeout(100);
      expect(await argsOf(page, "saveDraft")).toHaveLength(1);
      await page.locator("#compose-subject").fill("Quarterly numbers, final");
      await page.locator("#compose-subject").press("Escape");
      // A pending change is saved before the window closes.
      await expect.poll(async () => (await argsOf(page, "saveDraft")).length).toBe(2);
      await expect.poll(async () => (await argsOf(page, "closeComposer")).length).toBe(1);
      expect(await argsOf(page, "discardDraft")).toEqual([]);
    });

    test("ux-24: Escape closes the Send menu first, then the composer", async ({ page }) => {
      await page.goto("/?window=composer&draft=100");
      await page.getByRole("button", { name: "More ways to send" }).click();
      await expect(page.getByRole("menuitem", { name: "Send later…" })).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(page.getByRole("menuitem", { name: "Send later…" })).toHaveCount(0);
      expect(await argsOf(page, "closeComposer")).toEqual([]);
      await page.locator("#compose-subject").press("Escape");
      await expect.poll(async () => (await argsOf(page, "closeComposer")).length).toBe(1);
    });

    test("ux-24: Escape closes the inline reply and keeps the draft", async ({ page }) => {
      await openInbox(page);
      await page.locator(ROWS).first().click();
      await page.getByRole("button", { name: /^Reply$/ }).first().click();
      const composer = page.locator("section.composer");
      await expect(composer).toBeVisible();
      await page.locator("section.composer .ProseMirror").click();
      await page.keyboard.type("Thanks");
      await page.keyboard.press("Escape");
      await expect(composer).toHaveCount(0);
      await expect.poll(async () => (await argsOf(page, "saveDraft")).length).toBe(1);
      expect(await argsOf(page, "discardDraft")).toEqual([]);
    });
  });
}
