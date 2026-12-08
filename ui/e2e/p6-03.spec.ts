/**
 * Card p6-03 (D74): folders the user creates on a POP account, kept on this
 * computer. In WebKit against the stub bridge with synthetic data. The
 * approved screens are mail-pop-folder-menu, mail-pop-new-folder,
 * settings-rule-pop-folder, mail-pop-delete-folder and
 * mail-pop-delete-forever. The store, the queue and the POP3 backend behind
 * them are covered by the Rust tests.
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

/** A POP account with its fixed folders and three made here; stateful creation through the stub. */
function popAccount(options: { leaves: boolean; rules: unknown; inTrash?: boolean }) {
  const boxes = [
    { id: 1, name: "Inbox", role: "inbox", parentId: null, total: 3, unread: 1, listComplete: true },
    { id: 2, name: "Drafts", role: "drafts", parentId: null, total: 0, unread: 0, listComplete: true },
    { id: 3, name: "Sent", role: "sent", parentId: null, total: 2, unread: 0, listComplete: true },
    { id: 4, name: "Archive", role: "archive", parentId: null, total: 0, unread: 0, listComplete: true },
    { id: 5, name: "Trash", role: "trash", parentId: null, total: 4, unread: 0, listComplete: true },
    { id: 7, name: "Junk", role: "junk", parentId: null, total: 0, unread: 0, listComplete: true },
    { id: 10, name: "Orders", role: null, parentId: null, total: 128, unread: 2, listComplete: true },
    { id: 11, name: "Deliveries", role: null, parentId: null, total: 6, unread: 0, listComplete: true },
    { id: 12, name: "Returns", role: null, parentId: 11, total: 3, unread: 0, listComplete: true },
  ];
  // Deliveries, with Returns in it, moved into Deleted Items.
  if (options.inTrash) boxes.find((b) => b.id === 11)!.parentId = 5;
  let next = 100;
  window.__nomailerStubOverrides = {
    listAccounts: [
      {
        id: 1,
        name: "Harbor Shop",
        username: "shop@example.test",
        isDefault: true,
        calendar: false,
        contacts: false,
        downloadsMail: true,
        leavesOnServer: options.leaves,
      },
    ],
    listMailboxes: () => boxes,
    createMailbox: (_account: number, name: string, parentId: number | null) => {
      const made = { id: next++, name, role: null, parentId, total: 0, unread: 0, listComplete: true };
      boxes.push(made);
      return made;
    },
    folderDeletion: (id: number) => {
      // In Trash (5), or under a folder in it: for good.
      let at = boxes.find((b) => b.id === id);
      while (at && at.parentId !== null) {
        if (at.parentId === 5) return "permanently";
        at = boxes.find((b) => b.id === at!.parentId);
      }
      return "deletedItems";
    },
    getRules: () => {
      const r = options.rules as { folders: string[]; folderRoles: (string | null)[] };
      // The rule list follows the folders the stub holds.
      const path = (b: (typeof boxes)[number]): string => {
        const parent = boxes.find((x) => x.id === b.parentId);
        return parent ? `${path(parent)}/${b.name}` : b.name;
      };
      return { ...r, folders: boxes.map(path), folderRoles: boxes.map((b) => b.role) };
    },
  };
}

const rule = (name: string, folder: string) => ({
  block: name.length,
  name,
  enabled: true,
  rule: {
    name,
    enabled: true,
    conditions: [{ kind: "subject", text: name.toLowerCase() }],
    markRead: false,
    flag: false,
    action: "move",
    folder,
    stop: false,
  },
  summary: "",
  reason: null,
  canToggle: true,
  webmail: false,
  changed: false,
});

const RULES = {
  supported: true,
  script: null,
  base: "BASE-LOCAL",
  expected: "BASE-LOCAL",
  rows: [rule("Order confirmations", "Orders"), rule("Courier updates", "Deliveries"), rule("Old shop", "Shop")],
  folders: [],
  folderRoles: [],
  folderSeparator: "/",
  blocked: [],
  reserved: null,
  unreadable: null,
  pending: false,
  error: null,
  conflict: null,
  local: true,
  webmailFilters: [],
};

async function start(page: Page, leaves = true, inTrash = false) {
  // Subfolders start closed (card ux-69); these folders are opened so the test sees them.
  await page.addInitScript(() => localStorage.setItem("nomailer.folderTree", JSON.stringify(Object.fromEntries(Array.from({ length: 40 }, (_, i) => [i + 1, true])))));
  await page.addInitScript(popAccount, { leaves, rules: RULES, inTrash });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const folder = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Mailboxes" }).locator("ul.account-folders button[data-folder]", { hasText: name });

const isMac = (page: Page) => page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));

test("the folder menu of a POP folder offers New subfolder with its key and keeps the p4-19 items", async ({ page }) => {
  await start(page);
  await folder(page, "Orders").click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Folder actions" });
  const items = menu.getByRole("menuitem");
  // New subfolder… is the first row of the second group since card ux-112 (Mark all as read and Favourites come first).
  const newSub = items.filter({ hasText: "New subfolder…" });
  await expect(newSub).toContainText((await isMac(page)) ? "⇧⌘N" : "Ctrl+Shift+E");
  for (const name of ["Add to Favourites", "Mark all as read", "Export as .mbox…", "Rename folder…", "Move folder…", "Delete folder…"]) {
    await expect(menu.getByRole("menuitem", { name: new RegExp(`^${name.replace(/[.…]/g, ".")}`) })).toBeVisible();
  }
  await expect(menu.getByRole("menuitem", { name: /Share/ })).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: /Upload to server/ })).toHaveCount(0);
  await page.keyboard.press("Escape");

  // Inbox: only New subfolder…, no rename, move or delete.
  await folder(page, "Inbox").click({ button: "right" });
  await expect(menu.getByRole("menuitem", { name: /^New subfolder…/ })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: /^Rename folder…/ })).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: /^Delete folder…/ })).toHaveCount(0);
});

test("New folder from the account's header creates a top-level folder and selects it", async ({ page }) => {
  await start(page);
  await page.locator("button.account[data-account='1']").click({ button: "right" });
  await page.getByRole("menu", { name: "Account actions" }).getByRole("menuitem", { name: /^New folder…/ }).click();
  const dialog = page.getByRole("dialog", { name: "New folder" });
  await expect(dialog.getByLabel("Name")).toBeFocused();
  await expect(dialog.getByLabel("Put it in")).toHaveValue(/.*/);
  await expect(dialog.getByLabel("Put it in").locator("option:checked")).toHaveText("Harbor Shop · top level");
  await expect(dialog.locator("[data-local-line]")).toContainText("On this computer only");
  await dialog.getByRole("button", { name: "About folders on this computer" }).hover();
  await expect(dialog.getByRole("tooltip")).toContainText(
    "This is a POP account, so its folders and the mail in them are kept on this computer only. They do not appear in webmail or on other devices.",
  );
  await page.mouse.move(0, 0);
  const create = dialog.getByRole("button", { name: "Create" });
  await expect(create).toBeDisabled();
  await dialog.getByLabel("Name").fill("orders");
  await expect(dialog.getByRole("alert")).toHaveText("There is already a folder named “Orders” here.");
  await expect(create).toBeDisabled();
  await dialog.getByLabel("Name").fill("Suppliers");
  await expect(dialog.getByRole("alert")).toHaveCount(0);
  await dialog.getByLabel("Name").press("Enter");
  await expect(dialog).toBeHidden();
  expect(await argsOf(page, "createMailbox")).toEqual([[1, "Suppliers", null]]);
  await expect(folder(page, "Suppliers")).toHaveClass(/active/);
});

test("New subfolder opens under the folder, Escape cancels, and the shortcut works on a focused folder", async ({ page }) => {
  await start(page);
  await folder(page, "Deliveries").click({ button: "right" });
  await page.getByRole("menuitem", { name: /^New subfolder…/ }).click();
  const dialog = page.getByRole("dialog", { name: "New folder" });
  await expect(dialog.getByLabel("Put it in").locator("option:checked")).toContainText("Deliveries");
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  expect(await argsOf(page, "createMailbox")).toEqual([]);

  await folder(page, "Returns").click();
  await folder(page, "Returns").focus();
  await page.keyboard.press((await isMac(page)) ? "Meta+Shift+N" : "Control+Shift+E");
  await expect(dialog.getByLabel("Put it in").locator("option:checked")).toContainText("Returns");
  await dialog.getByLabel("Name").fill("Damaged");
  await dialog.getByRole("button", { name: "Create" }).click();
  expect(await argsOf(page, "createMailbox")).toEqual([[1, "Damaged", 12]]);
});

test("Delete folder says where it goes and names the rule that files into it", async ({ page }) => {
  await start(page);
  await folder(page, "Orders").click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Delete folder…/ }).click();
  const ask = page.getByRole("dialog", { name: "Delete folder “Orders”?" });
  await expect(ask).toContainText("The folder and its 128 messages move to Deleted Items. You can move it back from there.");
  await expect(ask.locator("[data-ask-notice]")).toHaveText(
    "The rule “Order confirmations” files mail into this folder. Until you choose another folder, that mail stays in the Inbox.",
  );
  await expect(ask.getByRole("button", { name: "Cancel" })).toBeFocused();
  await ask.getByRole("button", { name: "Delete" }).click();
  expect(await argsOf(page, "deleteMailbox")).toEqual([[10]]);

  // No rule, no notice; the Delete key on a focused folder opens it too.
  await folder(page, "Returns").click();
  await folder(page, "Returns").focus();
  await page.keyboard.press("Delete");
  const plain = page.getByRole("dialog", { name: "Delete folder “Returns”?" });
  await expect(plain).toBeVisible();
  await expect(plain.locator("[data-ask-notice]")).toHaveCount(0);
  await page.keyboard.press("Escape");

  // On a standard folder Delete does nothing, and never reaches the selected message.
  await folder(page, "Inbox").click();
  await page.locator("button.row").first().click();
  const before = (await page.evaluate(() => window.__nomailerStub!.calls.length)) as number;
  await folder(page, "Inbox").focus();
  await page.keyboard.press("Delete");
  await page.keyboard.press("Shift+Delete");
  const after = (await page.evaluate(
    (n) => (window.__nomailerStub!.calls as { method: string }[]).slice(n).map((c) => c.method),
    before,
  )) as string[];
  expect(after.filter((m) => /delete|destroy|move|trash/i.test(m))).toEqual([]);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
});

test("deleting a folder in Deleted Items for good says the server copies go too", async ({ page }) => {
  await start(page, true, true);
  await folder(page, "Deliveries").click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Delete folder…/ }).click();
  const ask = page.getByRole("alertdialog", { name: "Delete “Deliveries” for good?" });
  await expect(ask).toContainText(
    "Its 9 messages and the folder “Returns” in it are deleted from this computer. Copies left on the mail server are deleted too.",
  );
  await expect(ask).toContainText("This can’t be undone.");
  await expect(ask.getByRole("button", { name: "Cancel" })).toBeFocused();
  await ask.getByRole("button", { name: "Delete for good" }).click();
  expect(await argsOf(page, "deleteMailbox")).toEqual([[11]]);
});

test("without copies left on the server the sentence says so; Empty folder uses it too", async ({ page }) => {
  await start(page, false);
  await folder(page, "Deleted Items").click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Empty folder…/ }).click();
  const ask = page.getByRole("alertdialog", { name: "Empty Deleted Items?" });
  await expect(ask).toContainText("The 4 messages in Deleted Items are deleted from this computer. They are no longer on the mail server.");
  await ask.getByRole("button", { name: "Delete for good" }).click();
  expect(await argsOf(page, "emptyMailbox")).toEqual([[5]]);
});

/** The Settings dialog of the web layout on the Rules page (as in p6-02.spec.ts). */
async function openRules(page: Page, rules: unknown = RULES) {
  await page.addInitScript(() => {
    window.__nomailerStubProps = {
      hasComposerWindow: false,
      "calendar.reminders.inPage": true,
      "settings.window": false,
      "settings.hiddenPages": ["general", "notifications", "privacy", "import"],
      "settings.hidden": ["rename-account", "default-account", "updates", "licences"],
      "settings.passwordsKept": "memory",
    };
  });
  await page.addInitScript(popAccount, { leaves: true, rules });
  await page.goto("/");
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Rules", exact: true }).click();
  return settings;
}

test("a rule whose folder is gone is marked on the Rules page and asks for a folder", async ({ page }) => {
  const settings = await openRules(page);
  await expect(settings.locator("[data-folder-missing]")).toHaveCount(1);
  await expect(settings.getByText('Subject contains "old shop" · move to Shop (not found)')).toBeVisible();
  await expect(settings.getByText('Subject contains "order confirmations" · move to Orders (on this computer)')).toBeVisible();

  await settings.getByRole("button", { name: "Edit rules…" }).click();
  const dialog = page.getByRole("dialog", { name: "Rules" });
  const missing = dialog.locator('li[data-rule="Old shop"]');
  await expect(missing.locator("[data-folder-missing]")).toHaveText("Folder not found");
  await missing.getByRole("button", { name: /Edit/ }).click();
  const form = page.getByRole("dialog", { name: "Edit rule" });
  const select = form.getByLabel("Folder", { exact: true });
  await expect(select.locator("option:checked")).toHaveText("Choose a folder");
  await expect(select).toHaveAttribute("aria-invalid", "true");
  await form.getByRole("button", { name: "OK" }).click();
  await expect(form.getByRole("alert")).toHaveText("Choose a folder for this rule.");
});

test("the rule's folder list has the folders made here as a tree and New folder…", async ({ page }) => {
  const settings = await openRules(page);
  await settings.getByRole("button", { name: "Edit rules…" }).click();
  const dialog = page.getByRole("dialog", { name: "Rules" });
  await dialog.locator('li[data-rule="Courier updates"]').getByRole("button", { name: /Edit/ }).click();
  const form = page.getByRole("dialog", { name: "Edit rule" });
  const select = form.getByLabel("Folder", { exact: true });
  const texts = (await select.locator("option").allTextContents()).map((t) => t.replace(/ /g, " ").trimEnd());
  expect(texts).toEqual([
    "Inbox",
    "Sent",
    "Archive",
    "Junk",
    "Trash",
    "──────────",
    "Deliveries",
    "   Returns",
    "Orders",
    "──────────",
    "New folder…",
  ]);
  await expect(select.locator("option:checked")).toHaveText("Deliveries");

  // New folder… creates a top-level folder and chooses it; the rule's form stays.
  await select.selectOption({ label: "New folder…" });
  const nf = page.getByRole("dialog", { name: "New folder" });
  await expect(nf.getByLabel("Put it in").locator("option:checked")).toHaveText("Harbor Shop · top level");
  await nf.getByLabel("Name").fill("Couriers");
  await nf.getByRole("button", { name: "Create" }).click();
  await expect(nf).toBeHidden();
  expect(await argsOf(page, "createMailbox")).toEqual([[1, "Couriers", null]]);
  await expect(select.locator("option:checked")).toHaveText("Couriers");
  await form.getByRole("button", { name: "OK" }).click();
  await expect(dialog.locator('li[data-rule="Courier updates"]')).toContainText("move to Couriers (on this computer)");

  // Cancelled: the list keeps its choice.
  await dialog.locator('li[data-rule="Order confirmations"]').getByRole("button", { name: /Edit/ }).click();
  await select.selectOption({ label: "New folder…" });
  await page.getByRole("dialog", { name: "New folder" }).getByRole("button", { name: "Cancel" }).click();
  await expect(select.locator("option:checked")).toHaveText("Orders");
});

test("a [?] at the bottom of the Rules dialog shows its whole tooltip above the dialog", async ({ page }) => {
  // Distinct blocks: the list is keyed by them.
  const many = Array.from({ length: 14 }, (_, i) => ({ ...rule(`Rule ${i + 1}`, "Orders"), block: 20 + i }));
  const webmail = {
    ...rule("Forward to accounts", "Orders"),
    block: 99,
    rule: null,
    webmail: true,
    canToggle: false,
    summary: "Forward to accounts@example.test",
    reason: "NoMailer cannot edit forwarding rules.",
  };
  const settings = await openRules(page, { ...RULES, local: false, rows: [...many, webmail] });
  await settings.getByRole("button", { name: "Edit rules…" }).click();
  // A short window: the rule is at the very bottom of the dialog's scroll area.
  await page.setViewportSize({ width: 1000, height: 560 });
  const dialog = page.getByRole("dialog", { name: "Rules" });
  const help = dialog.locator('li[data-rule="Forward to accounts"]').getByRole("button", { name: "Why this rule is read-only" });
  await help.scrollIntoViewIfNeeded();
  await help.hover();
  const tip = dialog.locator('li[data-rule="Forward to accounts"]').getByRole("tooltip");
  await expect(tip).toBeVisible();
  await expect(tip).toContainText("NoMailer cannot edit forwarding rules.");
  const box = (await tip.boundingBox())!;
  const view = page.viewportSize()!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(view.width);
  expect(box.y + box.height).toBeLessThanOrEqual(view.height);
  // Nothing of the dialog covers or clips it: every corner is the tooltip itself.
  const corners = await tip.evaluate((el) => {
    const r = el.getBoundingClientRect();
    return [
      [r.left + 8, r.top + 8],
      [r.right - 8, r.top + 8],
      [r.left + 8, r.bottom - 8],
      [r.right - 8, r.bottom - 8],
    ].map(([x, y]) => {
      const hit = document.elementFromPoint(x!, y!);
      return el.contains(hit) ? true : `${hit?.tagName}.${hit?.className}`;
    });
  });
  expect(corners).toEqual([true, true, true, true]);
});

test("the Rules dialog's row actions sit on one line with the switch, as the approved screen draws them", async ({ page }) => {
  const webmail = { ...rule("Forward to accounts", "Orders"), block: 99, rule: null, webmail: true, canToggle: false, summary: "Forward", reason: "Edited in webmail." };
  const settings = await openRules(page, { ...RULES, local: false, rows: [...RULES.rows.slice(0, 2), webmail] });
  await settings.getByRole("button", { name: "Edit rules…" }).click();
  const rows = page.getByRole("list", { name: "Rules" }).locator("li");
  await expect(rows).toHaveCount(3);
  const measured = await rows.evaluateAll((lis) =>
    lis.map((li) => {
      const centre = (e: Element) => {
        const r = e.getBoundingClientRect();
        return Math.round(r.top + r.height / 2);
      };
      const actions = [...li.querySelectorAll(".a > *")];
      return {
        switch: centre(li.querySelector("input[type=checkbox]")!),
        centres: actions.map(centre),
        heights: actions.map((e) => Math.round(e.getBoundingClientRect().height)),
      };
    }),
  );
  for (const row of measured) {
    expect(row.heights).toEqual([26, 26, 26, 26]);
    expect(new Set(row.centres).size).toBe(1);
    expect(Math.abs(row.centres[0]! - row.switch)).toBeLessThanOrEqual(1);
  }
});
