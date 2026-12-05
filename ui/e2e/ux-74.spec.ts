/**
 * Card ux-74: New folder and New subfolder on every account that can create
 * folders, here a JMAP-style account (no `downloadsMail`). In WebKit against
 * the stub bridge with synthetic data; the POP account keeps its flows in
 * `p6-03.spec.ts`. The queue and the backends behind `createMailbox` are
 * covered by the Rust tests.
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

function account(options: { refuse?: boolean }) {
  const boxes: Record<string, unknown>[] = [
    { id: 1, name: "Inbox", role: "inbox", parentId: null, total: 3, unread: 1, listComplete: true },
    { id: 2, name: "Drafts", role: "drafts", parentId: null, total: 0, unread: 0, listComplete: true },
    { id: 5, name: "Deleted Items", role: "trash", parentId: null, total: 0, unread: 0, listComplete: true },
    { id: 10, name: "Projects", role: null, parentId: null, total: 4, unread: 0, listComplete: true },
    // A folder the server does not let the user create children in.
    { id: 11, name: "Shared notes", role: null, parentId: null, total: 1, unread: 0, listComplete: true, rights: ["mayReadItems"] },
    // A folder kept on this computer only (card ux-41).
    { id: 12, name: "Old mail", role: null, parentId: null, total: 2, unread: 0, listComplete: true, local: true },
  ];
  let next = 100;
  window.__nomailerStubOverrides = {
    listAccounts: [{ id: 1, name: "Harbor Shop", username: "shop@example.test", isDefault: true, calendar: false, contacts: false }],
    listMailboxes: () => boxes,
    createMailbox: (_account: number, name: string, parentId: number | null) => {
      if (options.refuse) throw new Error("The server does not allow folders there.");
      const made = { id: next++, name, role: null, parentId, total: 0, unread: 0, listComplete: true };
      boxes.push(made);
      return made;
    },
  };
}

async function start(page: Page, refuse = false) {
  await page.addInitScript(() => localStorage.setItem("nomailer.folderTree", JSON.stringify(Object.fromEntries(Array.from({ length: 40 }, (_, i) => [i + 1, true])))));
  await page.addInitScript(account, { refuse });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const folder = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Mailboxes" }).locator("ul.account-folders button[data-folder]", { hasText: name });

const isMac = (page: Page) => page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));

test("the account header offers New folder and the dialog has no 'On this computer only' line", async ({ page }) => {
  await start(page);
  await page.locator("button.account[data-account='1']").click({ button: "right" });
  const item = page.getByRole("menu", { name: "Account actions" }).getByRole("menuitem", { name: /^New folder…/ });
  await expect(item).toContainText((await isMac(page)) ? "⇧⌘N" : "Ctrl+Shift+E");
  await item.click();
  const dialog = page.getByRole("dialog", { name: "New folder" });
  await expect(dialog.getByLabel("Put it in").locator("option:checked")).toHaveText("Harbor Shop · top level");
  await expect(dialog.locator("[data-local-line]")).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "About folders on this computer" })).toHaveCount(0);
  await dialog.getByLabel("Name").fill("projects");
  await expect(dialog.getByRole("alert")).toHaveText("There is already a folder named “Projects” here.");
  await dialog.getByLabel("Name").fill("Suppliers");
  await dialog.getByLabel("Name").press("Enter");
  await expect(dialog).toBeHidden();
  expect(await argsOf(page, "createMailbox")).toEqual([[1, "Suppliers", null]]);
  await expect(folder(page, "Suppliers")).toHaveClass(/active/);
});

test("New subfolder is on folders that can have children, not on those the server or this computer rules out", async ({ page }) => {
  await start(page);
  const menu = page.getByRole("menu", { name: "Folder actions" });
  await folder(page, "Projects").click({ button: "right" });
  await expect(menu.getByRole("menuitem", { name: /^New subfolder…/ })).toBeVisible();
  await menu.getByRole("menuitem", { name: /^New subfolder…/ }).click();
  const dialog = page.getByRole("dialog", { name: "New folder" });
  await expect(dialog.getByLabel("Put it in").locator("option:checked")).toContainText("Projects");
  await dialog.getByLabel("Name").fill("2027");
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(dialog).toBeHidden();
  expect(await argsOf(page, "createMailbox")).toEqual([[1, "2027", 10]]);

  await folder(page, "Shared notes").click({ button: "right" });
  await expect(menu.getByRole("menuitem", { name: /^Mark all as read/ })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: /^New subfolder…/ })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await folder(page, "Old mail").click({ button: "right" });
  await expect(menu.getByRole("menuitem", { name: /^New subfolder…/ })).toHaveCount(0);
});

test("the shortcut opens New folder under the focused folder", async ({ page }) => {
  await start(page);
  await folder(page, "Projects").click();
  await folder(page, "Projects").focus();
  await page.keyboard.press((await isMac(page)) ? "Meta+Shift+N" : "Control+Shift+E");
  const dialog = page.getByRole("dialog", { name: "New folder" });
  await expect(dialog.getByLabel("Put it in").locator("option:checked")).toContainText("Projects");
});

test("a refusal from the server stays in the dialog", async ({ page }) => {
  await start(page, true);
  await page.locator("button.account[data-account='1']").click({ button: "right" });
  await page.getByRole("menuitem", { name: /^New folder…/ }).click();
  const dialog = page.getByRole("dialog", { name: "New folder" });
  await dialog.getByLabel("Name").fill("Nope");
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(dialog.getByRole("alert")).toContainText("The server does not allow folders there.");
});

test("Move to folder: New folder… creates under the chosen folder and selects it; Move still needs a click", async ({ page }) => {
  await start(page);
  await page.locator("button.row").first().click();
  await page.keyboard.press("Meta+Shift+V");
  const dialog = page.getByRole("dialog", { name: "Move to folder" });
  await expect(dialog).toBeVisible();
  await dialog.locator("#move-10").click();
  await dialog.getByRole("button", { name: "New folder…" }).click();
  await expect(dialog.getByText("New folder in Projects")).toBeVisible();
  await dialog.getByPlaceholder("Folder name").fill("Archive 2027");
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(dialog.getByRole("option", { name: /Archive 2027/ })).toHaveAttribute("aria-selected", "true");
  expect(await argsOf(page, "createMailbox")).toEqual([[1, "Archive 2027", 10]]);
  expect(await argsOf(page, "moveEmail")).toEqual([]);
  await expect(dialog.getByRole("button", { name: "Move", exact: true })).toBeEnabled();
});
