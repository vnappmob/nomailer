/**
 * Card p6-02 (D73): rules of a POP account run on this computer, in WebKit
 * against the stub bridge with synthetic data. The approved screen is
 * settings-rules-pop: the line "Rules run on this computer · not synced"
 * with its [?], the read-only warning about webmail filters that keep mail
 * from the Inbox, folders on this computer only, and no "synced with
 * webmail" line. Applying the rules at download is covered by the Rust
 * tests.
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

const rule = (name: string, over: Record<string, unknown> = {}) => ({
  name,
  enabled: true,
  conditions: [{ kind: "subject", text: name.toLowerCase() }],
  markRead: false,
  flag: false,
  action: "move",
  folder: "Archive",
  stop: false,
  ...over,
});

const row = (block: number, r: ReturnType<typeof rule>) => ({
  block,
  name: r.name,
  enabled: true,
  rule: r,
  summary: "",
  reason: null,
  canToggle: true,
  webmail: false,
  changed: false,
});

const FILTERS = [
  { name: "Newsletters", summary: 'Subject contains "newsletter" · move to Newsletters' },
  { name: "Supplier quotes", summary: 'Sender contains "quotes@" · move to Quotes' },
];

const POP = {
  supported: true,
  script: null,
  base: "BASE-LOCAL",
  expected: "BASE-LOCAL",
  rows: [
    row(1, rule("Order confirmations", { conditions: [{ kind: "subject", text: "Order #" }], markRead: true })),
    row(2, rule("Courier updates", { conditions: [{ kind: "from", text: "tracking@" }], folder: "Junk" })),
  ],
  folders: ["Inbox", "Drafts", "Sent", "Archive", "Junk", "Trash"],
  blocked: [],
  reserved: null,
  unreadable: null,
  pending: false,
  error: null,
  conflict: null,
  local: true,
  webmailFilters: FILTERS,
};

/** The web client's Settings in a dialog (as in p5-09.spec.ts) on the Rules page. */
async function openPage(page: Page, rules: unknown) {
  await page.addInitScript((r) => {
    window.__nomailerStubProps = {
      hasComposerWindow: false,
      "calendar.reminders.inPage": true,
      "settings.window": false,
      "settings.hiddenPages": ["general", "notifications", "privacy", "import"],
      "settings.hidden": ["rename-account", "default-account", "updates", "licences"],
      "settings.passwordsKept": "memory",
    };
    window.__nomailerStubOverrides = { getRules: r };
  }, rules);
  await page.goto("/");
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Rules", exact: true }).click();
  return settings;
}

test("the Rules page of a POP account says the rules run here and lists the webmail filters", async ({ page }) => {
  const settings = await openPage(page, POP);
  await expect(settings.getByText("Rules run on this computer · not synced")).toBeVisible();
  await expect(settings.getByText("Rules run on the server.")).toHaveCount(0);
  await settings.getByRole("button", { name: "About rules for this account" }).hover();
  await expect(settings.getByRole("tooltip").filter({ hasText: "This is a POP account" })).toContainText(
    "rules run here when NoMailer downloads mail, from top to bottom. They are not synced to webmail or to other devices. Mail already in folders is not touched; use Run now in Mail for that.",
  );
  await page.mouse.move(0, 0);

  const warning = settings.locator("[data-webmail-filters]");
  await expect(warning).toContainText("Some mail will not reach NoMailer");
  await expect(warning.getByRole("listitem")).toHaveText([
    'Newsletters · Subject contains "newsletter" · move to Newsletters',
    'Supplier quotes · Sender contains "quotes@" · move to Quotes',
  ]);
  await expect(warning).toContainText("Change or remove these filters in webmail. NoMailer only reads them.");
  // Read-only: no buttons besides the [?].
  await expect(warning.getByRole("button")).toHaveCount(1);
  await warning.getByRole("button", { name: "Why mail is missing" }).hover();
  await expect(warning.getByRole("tooltip")).toContainText(
    "Webmail filters on the server move these messages out of the Inbox before NoMailer downloads it. POP only downloads the Inbox, so they stay on the server.",
  );

  // The rules name their folders as on this computer.
  await expect(settings.getByText('Subject contains "Order #" · move to Archive (on this computer), mark as read')).toBeVisible();
  await expect(settings.getByText('Sender contains "tracking@" · move to Junk (on this computer)')).toBeVisible();
});

test("without readable filters that move mail there is no warning", async ({ page }) => {
  const settings = await openPage(page, { ...POP, webmailFilters: [] });
  await expect(settings.getByText("Rules run on this computer · not synced")).toBeVisible();
  await expect(settings.locator("[data-webmail-filters]")).toHaveCount(0);
  await expect(settings.getByText("Some mail will not reach NoMailer")).toHaveCount(0);
});

test("the dialog and form are the usual ones, with the local line and local folders", async ({ page }) => {
  const settings = await openPage(page, POP);
  await settings.getByRole("button", { name: "Edit rules…" }).click();
  const dialog = page.getByRole("dialog", { name: "Rules" });
  await expect(dialog.getByText("Rules run on this computer · not synced")).toBeVisible();
  await expect(dialog.getByText("Runs on the server · synced with webmail")).toHaveCount(0);
  await expect(dialog.getByText("Created in webmail")).toHaveCount(0);
  await dialog.getByRole("button", { name: "About rules for this account" }).hover();
  await expect(dialog.getByRole("tooltip").filter({ hasText: "This is a POP account" })).toBeVisible();
  await page.mouse.move(0, 0);
  await expect(dialog.locator("li[data-rule]")).toHaveCount(2);

  await dialog.getByRole("button", { name: "New rule…" }).click();
  const form = page.getByRole("dialog", { name: "New rule" });
  await expect(form.getByText("Created in webmail")).toHaveCount(0);
  await form.getByLabel("Rule name").fill("Invoices");
  await form.getByLabel("Text").fill("invoice");
  const folder = form.getByLabel("Folder", { exact: true });
  await expect(folder.locator("option")).toHaveText(["Inbox", "Drafts", "Sent", "Archive", "Junk", "Trash"]);
  await folder.selectOption("Archive");
  await form.getByRole("button", { name: "OK" }).click();
  await expect(dialog.locator('li[data-rule="Invoices"]')).toContainText("move to Archive (on this computer)");
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect(dialog).toBeHidden();
  const [[, base, expected, rows, replace]] = (await argsOf(page, "setRules")) as [number, string, string, { block: number | null; rule: unknown }[], boolean][];
  expect([base, expected, replace]).toEqual(["BASE-LOCAL", "BASE-LOCAL", false]);
  expect(rows).toHaveLength(3);
  expect(rows[2]).toMatchObject({ block: null, rule: { name: "Invoices", action: "move", folder: "Archive" } });
});

test("an account with server rules keeps the webmail line", async ({ page }) => {
  const settings = await openPage(page, { ...POP, local: false, webmailFilters: FILTERS });
  await expect(settings.getByText("Rules run on the server.")).toBeVisible();
  await expect(settings.getByText("Rules run on this computer · not synced")).toHaveCount(0);
  // The warning is for POP accounts only.
  await expect(settings.locator("[data-webmail-filters]")).toHaveCount(0);
  await settings.getByRole("button", { name: "Edit rules…" }).click();
  await expect(page.getByRole("dialog", { name: "Rules" }).getByText("Runs on the server · synced with webmail")).toBeVisible();
});
