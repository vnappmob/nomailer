/**
 * Card p5-09 (D72): rules kept in step with webmail, in WebKit against the
 * stub bridge with synthetic data. The approved screens: the mixed list
 * (settings-rules-webmail), editing a rule written in webmail
 * (settings-rule-edit-webmail) and the list after webmail changed it
 * (settings-rules-changed), plus deleting a read-only rule and the [?]
 * help. What the core does with the rows is covered by the Rust tests.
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
  folder: "Projects",
  stop: false,
  ...over,
});

const ROWS = [
  {
    block: 1,
    name: "Harbor Supplies invoices",
    enabled: true,
    rule: rule("Harbor Supplies invoices", { conditions: [{ kind: "from", text: "harbor-supplies.example.test" }], flag: true }),
    summary: "",
    reason: null,
    canToggle: true,
    webmail: false,
    changed: false,
  },
  {
    block: 2,
    name: "Forward deliveries to Duc",
    enabled: true,
    rule: null,
    summary: 'Subject contains "delivery" · forward to duc.pham@example.test, keep a copy',
    reason: "Forwarding is set up in webmail.",
    canToggle: true,
    webmail: true,
    changed: false,
  },
  {
    block: 3,
    name: "Pilot Users Group",
    enabled: true,
    rule: rule("Pilot Users Group", { conditions: [{ kind: "to", text: "pilot@example.test" }], markRead: true }),
    summary: "",
    reason: null,
    canToggle: true,
    webmail: true,
    changed: false,
  },
  {
    block: 4,
    name: "Customs notices",
    enabled: true,
    rule: null,
    summary: 'Sender matches a pattern, or Subject contains "customs" · move to Warehouse',
    reason: "It uses “any of these conditions” and a pattern, which NoMailer cannot edit.",
    canToggle: false,
    webmail: true,
    changed: false,
  },
];

const VIEW = {
  supported: true,
  script: "roundcube",
  base: "BASE-1",
  expected: "BASE-1",
  rows: ROWS,
  folders: ["Inbox", "Projects", "Vendors"],
  blocked: [],
  reserved: null,
  unreadable: null,
  pending: false,
  error: null,
  conflict: null,
};

/** The web client's Settings in a dialog (as in web-settings.spec.ts), with `answers` from the stub. */
async function openRules(page: Page, answers: Record<string, unknown>) {
  await page.addInitScript((a) => {
    window.__nomailerStubProps = {
      hasComposerWindow: false,
      "calendar.reminders.inPage": true,
      "settings.window": false,
      "settings.hiddenPages": ["general", "notifications", "privacy", "import"],
      "settings.hidden": ["rename-account", "default-account", "updates", "licences"],
      "settings.passwordsKept": "memory",
    };
    // A list of answers is given out one call at a time; the last repeats.
    // `{ before, after, when }` answers `after` once `when` was called.
    const overrides: Record<string, unknown> = {};
    for (const [name, value] of Object.entries(a)) {
      if (Array.isArray(value)) {
        let n = 0;
        overrides[name] = () => value[Math.min(n++, value.length - 1)];
      } else if (value && typeof value === "object" && "when" in value) {
        const v = value as { before: unknown; after: unknown; when: string };
        overrides[name] = () =>
          (window.__nomailerStub?.calls ?? []).some((c) => c.method === v.when) ? v.after : v.before;
      } else {
        overrides[name] = value;
      }
    }
    window.__nomailerStubOverrides = overrides;
  }, answers);
  await page.goto("/");
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Rules", exact: true }).click();
  await settings.getByRole("button", { name: "Edit rules…" }).click();
  const dialog = page.getByRole("dialog", { name: "Rules" });
  await expect(dialog.getByRole("heading", { name: "Rules" })).toBeVisible();
  return dialog;
}

const row = (page: Page, name: string) => page.locator(`li[data-rule="${name}"]`);

test("the list mixes rules NoMailer edits with read-only rules from webmail", async ({ page }) => {
  const dialog = await openRules(page, { getRules: [VIEW] });
  await expect(dialog.getByText("Runs on the server · synced with webmail")).toBeVisible();
  await expect(dialog.locator("li[data-rule]")).toHaveCount(4);
  // Only rules nomailer cannot edit carry the tag.
  await expect(dialog.getByText("Created in webmail", { exact: true })).toHaveCount(2);
  await expect(row(page, "Harbor Supplies invoices")).toContainText('Sender contains "harbor-supplies.example.test" · move to Projects, flag');
  await expect(row(page, "Forward deliveries to Duc")).toContainText("forward to duc.pham@example.test, keep a copy");
  // Edit is disabled for them, with the tooltip of the design.
  const fwdEdit = row(page, "Forward deliveries to Duc").getByRole("button", { name: "Edit Forward deliveries to Duc" });
  await expect(fwdEdit).toBeDisabled();
  await expect(row(page, "Forward deliveries to Duc").locator('[title="Edit this rule in webmail"]')).toHaveCount(1);
  // A rule that is not one `if` cannot be switched; one that is can.
  await expect(row(page, "Customs notices").getByRole("checkbox")).toBeDisabled();
  await expect(row(page, "Forward deliveries to Duc").getByRole("checkbox")).toBeEnabled();
  // Switching and moving a read-only rule are saved as its block, never its text.
  await row(page, "Forward deliveries to Duc").getByRole("checkbox").uncheck();
  await row(page, "Customs notices").getByRole("button", { name: "Move up" }).click();
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect(dialog).toBeHidden();
  const [[, base, expected, rows, replace]] = (await argsOf(page, "setRules")) as [number, string, string, { block: number; enabled: boolean; rule: unknown }[], boolean][];
  expect([base, expected, replace]).toEqual(["BASE-1", "BASE-1", false]);
  expect(rows).toEqual([
    { block: 1, enabled: true, rule: null },
    { block: 2, enabled: false, rule: null },
    { block: 4, enabled: true, rule: null },
    { block: 3, enabled: true, rule: null },
  ]);
});

test("the [?] opens on hover, Tab and click, and Escape closes it", async ({ page }) => {
  const dialog = await openRules(page, { getRules: [VIEW] });
  const help = dialog.getByRole("button", { name: "About rules and webmail" });
  const tip = dialog.getByRole("tooltip").filter({ hasText: "The server runs these rules on new mail from top to bottom" });
  await expect(tip).toBeHidden();
  await help.hover();
  await expect(tip).toBeVisible();
  await page.mouse.move(0, 0);
  await expect(tip).toBeHidden();
  await help.focus();
  await expect(tip).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tip).toBeHidden();
  // Escape closed the tip, not the dialog.
  await expect(dialog).toBeVisible();
  await page.mouse.move(0, 0);
  await help.click();
  await expect(tip).toBeVisible();
  // The reason of a read-only rule is behind its own [?].
  const why = row(page, "Customs notices").getByRole("button", { name: "Why this rule is read-only" });
  await why.hover();
  await expect(row(page, "Customs notices").getByRole("tooltip")).toContainText(
    "It uses “any of these conditions” and a pattern, which NoMailer cannot edit. NoMailer keeps this rule as it is",
  );
});

test("a rule written in webmail that NoMailer understands is edited with the same form", async ({ page }) => {
  await openRules(page, { getRules: [VIEW] });
  await row(page, "Pilot Users Group").getByRole("button", { name: "Edit Pilot Users Group" }).click();
  const form = page.getByRole("dialog", { name: "Edit rule" });
  await expect(form.getByText("Created in webmail")).toBeVisible();
  await form.getByRole("button", { name: "About this rule" }).hover();
  await expect(form.getByRole("tooltip")).toContainText("Saving here changes it in webmail too.");
  await expect(form.getByLabel("Rule name")).toHaveValue("Pilot Users Group");
  await form.getByLabel("Flag the message").check();
  await form.getByRole("button", { name: "OK" }).click();
  const dialog = page.getByRole("dialog", { name: "Rules" });
  await expect(row(page, "Pilot Users Group")).toContainText("mark as read, flag");
  await dialog.getByRole("button", { name: "OK" }).click();
  const [[, , , rows]] = (await argsOf(page, "setRules")) as [number, string, string, { block: number; rule: { flag: boolean } | null }[]][];
  expect(rows.map((r) => [r.block, r.rule === null])).toEqual([
    [1, true],
    [2, true],
    [3, false],
    [4, true],
  ]);
  expect(rows[2]!.rule!.flag).toBe(true);
});

test("deleting a read-only rule asks first, saying webmail loses it too", async ({ page }) => {
  const dialog = await openRules(page, { getRules: [VIEW] });
  await row(page, "Forward deliveries to Duc").getByRole("button", { name: "Delete Forward deliveries to Duc" }).click();
  const ask = page.getByRole("alertdialog", { name: "Delete rule" });
  await expect(ask).toContainText("Delete this rule?");
  await expect(ask).toContainText("“Forward deliveries to Duc” was created in webmail; it is removed there too.");
  await ask.getByRole("button", { name: "Cancel" }).click();
  await expect(row(page, "Forward deliveries to Duc")).toBeVisible();
  await row(page, "Forward deliveries to Duc").getByRole("button", { name: "Delete Forward deliveries to Duc" }).click();
  await page.getByRole("alertdialog", { name: "Delete rule" }).getByRole("button", { name: "Delete" }).click();
  await expect(row(page, "Forward deliveries to Duc")).toHaveCount(0);
  // A rule nomailer edits goes without a question.
  await row(page, "Harbor Supplies invoices").getByRole("button", { name: "Delete Harbor Supplies invoices" }).click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await dialog.getByRole("button", { name: "OK" }).click();
  const [[, , , rows]] = (await argsOf(page, "setRules")) as [number, string, string, { block: number }[]][];
  expect(rows.map((r) => r.block)).toEqual([3, 4]);
});

const CHANGED_ROWS = ROWS.map((r) =>
  r.block === 1 ? { ...r, rule: rule("Harbor Supplies invoices", { conditions: [{ kind: "from", text: "harbor-supplies.example.test" }], flag: true, markRead: true }) } : r,
);
const CONFLICT = {
  base: "MERGED",
  expected: "BASE-2",
  rows: [
    { ...CHANGED_ROWS[0]!, rule: { ...CHANGED_ROWS[0]!.rule!, stop: true }, changed: true },
    ...CHANGED_ROWS.slice(1),
  ],
  blocked: [],
  mine: { edited: ["Harbor Supplies invoices"], added: [], deleted: [], turnedOn: [], turnedOff: ["Pilot Users Group"], moved: false, blocked: false, overlap: ["Harbor Supplies invoices"] },
};
const SERVER_NOW = { ...VIEW, base: "BASE-2", expected: "BASE-2", rows: CHANGED_ROWS };

test("when webmail changed the rules, nothing is overwritten and my changes can be applied again", async ({ page }) => {
  const dialog = await openRules(page, {
    getRules: { before: VIEW, after: SERVER_NOW, when: "setRules" },
    setRules: [{ conflict: CONFLICT }, { conflict: null }],
  });
  await row(page, "Pilot Users Group").getByRole("checkbox").uncheck();
  await dialog.getByRole("button", { name: "OK" }).click();
  const notice = dialog.getByRole("status");
  await expect(notice).toContainText("Rules changed in webmail. The list has been reloaded.");
  await expect(notice).toContainText("Your changes were not saved.");
  // The list is webmail's, with its change marked.
  await expect(row(page, "Harbor Supplies invoices")).toContainText("Changed in webmail");
  await expect(row(page, "Harbor Supplies invoices")).toContainText("mark as read");
  await expect(row(page, "Pilot Users Group").getByRole("checkbox")).toBeChecked();
  await notice.getByRole("button", { name: "Your unsaved changes" }).hover();
  await expect(notice.getByRole("tooltip")).toContainText(
    "You edited “Harbor Supplies invoices” and turned off “Pilot Users Group”. “Harbor Supplies invoices” was also changed in webmail.",
  );
  await notice.getByRole("button", { name: "Apply my changes again" }).click();
  await expect(dialog.getByRole("status")).toHaveCount(0);
  await expect(row(page, "Harbor Supplies invoices")).toContainText("stop processing more rules");
  await expect(row(page, "Harbor Supplies invoices")).toContainText("Changed in webmail");
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect(dialog).toBeHidden();
  const saves = (await argsOf(page, "setRules")) as [number, string, string][];
  expect(saves.map((a) => [a[1], a[2]])).toEqual([
    ["BASE-1", "BASE-1"],
    ["MERGED", "BASE-2"],
  ]);
});

test("keeping the webmail version drops a save the server refused", async ({ page }) => {
  const refused = { ...SERVER_NOW, conflict: CONFLICT };
  const dialog = await openRules(page, { getRules: { before: refused, after: SERVER_NOW, when: "dismissRulesFailure" } });
  const notice = dialog.getByRole("status");
  await expect(notice).toContainText("Rules changed in webmail. The list has been reloaded.");
  await notice.getByRole("button", { name: "Keep the webmail version" }).click();
  await expect(dialog.getByRole("status")).toHaveCount(0);
  await expect.poll(() => argsOf(page, "dismissRulesFailure")).toHaveLength(1);
  await expect(row(page, "Harbor Supplies invoices")).not.toContainText("stop processing more rules");
  await dialog.getByRole("button", { name: "OK" }).click();
  const [[, base, expected]] = (await argsOf(page, "setRules")) as [number, string, string][];
  expect([base, expected]).toEqual(["BASE-2", "BASE-2"]);
});
