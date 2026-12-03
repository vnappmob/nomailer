/**
 * Card ux-68, against the stub bridge with synthetic data:
 *
 * - View rule (design reference `settings-rule-view-webmail`): a rule
 *   created in webmail that nomailer cannot edit opens read-only from View…
 *   or a double click, with the reason at the top, every field locked, the
 *   parts nomailer cannot show as their Sieve text, and "Duplicate as new
 *   rule" only when there is something a copy can keep.
 * - The form pattern of Account details (label column, controls, helper
 *   text below, commit buttons only in the footer) on the approved tabs
 *   `settings-acct-sheet-remove`, `-server-switch`, `-sharing` and
 *   `-subscription`.
 *
 * `NOMAILER_E2E_SHOTS=<dir>` keeps a screenshot of each screen there.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDetails } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const env = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env;
const shot = (page: Page, name: string) => page.screenshot({ animations: "disabled", path: `${env.NOMAILER_E2E_SHOTS ?? "test-results"}/ux-68-${name}.png` });

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const rule = (name: string, over: Record<string, unknown> = {}) => ({
  name,
  enabled: true,
  conditions: [] as { kind: string; text: string }[],
  markRead: false,
  flag: false,
  action: "keep",
  folder: "",
  stop: false,
  ...over,
});

const row = (over: Record<string, unknown>) => ({
  summary: "",
  reason: null,
  canToggle: true,
  webmail: true,
  changed: false,
  parts: null,
  ...over,
});

const ROWS = [
  row({
    block: 1,
    name: "Harbor Supplies invoices",
    enabled: true,
    rule: rule("Harbor Supplies invoices", { conditions: [{ kind: "from", text: "harbor-supplies.example.test" }], flag: true, action: "move", folder: "Vendors" }),
    webmail: false,
  }),
  row({
    block: 2,
    name: "Forward deliveries to Duc",
    enabled: true,
    rule: null,
    summary: 'Subject contains "delivery" · forward to duc.pham@example.test, keep a copy',
    reason: "Forwarding is set up in webmail.",
    parts: {
      rule: rule("Forward deliveries to Duc", { conditions: [{ kind: "subject", text: "delivery" }] }),
      otherConditions: [],
      otherActions: ['redirect :copy "duc.pham@example.test";'],
      whole: null,
      notCopied: ["forwarding to duc.pham@example.test"],
      copyable: true,
    },
  }),
  row({
    block: 3,
    name: "Customs notices",
    enabled: true,
    rule: null,
    summary: 'Sender matches a pattern, or Subject contains "customs" · move to Warehouse',
    reason: "It uses “any of these conditions” and a pattern, which NoMailer cannot edit.",
    canToggle: false,
    parts: {
      rule: rule("Customs notices", { action: "move", folder: "Warehouse" }),
      otherConditions: ['anyof (header :regex "from" "^notice-[0-9]+@customs\\.example\\.test$", header :contains "subject" "customs")'],
      otherActions: [],
      whole: null,
      notCopied: ["“any of these conditions”", "a pattern"],
      copyable: true,
    },
  }),
  row({
    block: 4,
    name: "Away in December",
    enabled: true,
    rule: null,
    summary: "Between two dates · reply automatically",
    reason: "It uses dates and an automatic reply, which NoMailer cannot edit.",
    parts: {
      rule: rule("Away in December"),
      otherConditions: ['currentdate :value "ge" "date" "2026-12-20"', 'currentdate :value "le" "date" "2026-12-31"'],
      otherActions: ['vacation :days 1 :subject "Away" "<b>Not markup</b>";'],
      whole: null,
      notCopied: ["dates", "an automatic reply"],
      copyable: false,
    },
  }),
];

const VIEW = {
  supported: true,
  script: "roundcube",
  base: "BASE-1",
  expected: "BASE-1",
  rows: ROWS,
  folders: ["Inbox", "Vendors", "Warehouse", "Trash"],
  blocked: [],
  reserved: null,
  unreadable: null,
  pending: false,
  error: null,
  conflict: null,
};

/** The web client's Settings in a dialog (as in p5-09.spec.ts), on Rules, Edit rules…. */
async function openRules(page: Page) {
  await page.setViewportSize({ width: 1040, height: 820 });
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript((view) => {
    window.__nomailerStubProps = {
      hasComposerWindow: false,
      "calendar.reminders.inPage": true,
      "settings.window": false,
      "settings.hiddenPages": ["general", "notifications", "privacy", "import"],
      "settings.hidden": ["rename-account", "default-account", "updates", "licences"],
      "settings.passwordsKept": "memory",
    };
    window.__nomailerStubOverrides = { getRules: view };
  }, VIEW);
  await page.goto("/");
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Rules", exact: true }).click();
  await settings.getByRole("button", { name: "Edit rules…" }).click();
  await expect(page.getByRole("dialog", { name: "Rules" }).getByRole("heading", { name: "Rules" })).toBeVisible();
}

const ruleRow = (page: Page, name: string) => page.locator(`li[data-rule="${name}"]`);

test("View… opens a forwarding rule read-only, with its Sieve text and Duplicate", async ({ page }) => {
  await openRules(page);
  // Read-only rules offer View… where editable ones offer Edit….
  await expect(ruleRow(page, "Harbor Supplies invoices").getByRole("button", { name: "Edit Harbor Supplies invoices" })).toBeVisible();
  await expect(ruleRow(page, "Forward deliveries to Duc").getByRole("button", { name: "Edit Forward deliveries to Duc" })).toHaveCount(0);
  await ruleRow(page, "Forward deliveries to Duc").getByRole("button", { name: "View Forward deliveries to Duc" }).click();

  const view = page.getByRole("dialog", { name: "View rule" });
  await expect(view.getByRole("heading", { name: "View rule" })).toBeVisible();
  await expect(view.locator("[data-ro-strip]")).toContainText("Read only. Forwarding is set up in webmail.");
  await expect(view.locator("[data-ro-strip]")).toContainText("You can move, turn off or delete this rule in the list. To change it, use webmail.");
  // Every field is locked, yet reached with Tab and read as read only.
  await expect(view.getByLabel("Rule name")).toHaveValue("Forward deliveries to Duc");
  await expect(view.getByLabel("Rule name")).not.toBeEditable();
  await expect(view.getByLabel("Condition", { exact: true })).toHaveValue("Subject contains");
  await expect(view.getByLabel("Text", { exact: true })).toHaveValue("delivery");
  await expect(view.getByLabel("Text", { exact: true })).not.toBeEditable();
  const markRead = view.getByRole("checkbox", { name: "Mark as read" });
  await expect(markRead).toHaveAttribute("aria-readonly", "true");
  await markRead.click();
  await expect(markRead).not.toBeChecked();
  await expect(view.getByRole("radio", { name: "Leave it where it is" })).toBeChecked();
  await view.getByRole("radio", { name: "Move to folder" }).click();
  await expect(view.getByRole("radio", { name: "Leave it where it is" })).toBeChecked();
  await expect(view.getByRole("button", { name: "Add a condition" })).toHaveCount(0);
  await expect(view.getByRole("button", { name: "Remove condition" })).toHaveCount(0);
  // The part nomailer cannot show is its Sieve text, as text, never hidden.
  const sieve = view.locator("pre[data-sieve=actions]");
  await expect(sieve).toBeVisible();
  await expect(sieve).toHaveText('redirect :copy "duc.pham@example.test";');
  await expect(sieve).toHaveCSS("font-family", /monospace/);
  await expect(view.getByText("Also in this rule")).toBeVisible();
  // No Open in webmail; Close and Duplicate only.
  await expect(view.getByRole("button", { name: /webmail/i })).toHaveCount(0);
  await expect(view.getByRole("button", { name: "Duplicate as new rule" })).toBeVisible();
  await shot(page, "rule-view-webmail");

  await view.getByRole("button", { name: "Close" }).click();
  await expect(page.getByRole("dialog", { name: "Rules" })).toBeVisible();
  // Closing changed nothing.
  await page.getByRole("dialog", { name: "Rules" }).getByRole("button", { name: "OK" }).click();
  const [[, , , rows]] = (await argsOf(page, "setRules")) as [number, string, string, { block: number | null; rule: unknown }[]][];
  expect(rows.map((r) => [r.block, r.rule === null])).toEqual([
    [1, true],
    [2, true],
    [3, true],
    [4, true],
  ]);
});

test("Duplicate as new rule makes an editable copy and leaves the original as it is", async ({ page }) => {
  await openRules(page);
  // A double click on the row opens it too.
  await ruleRow(page, "Forward deliveries to Duc").locator("b").dblclick();
  const view = page.getByRole("dialog", { name: "View rule" });
  await view.getByRole("button", { name: "Duplicate as new rule" }).click();

  const form = page.getByRole("dialog", { name: "New rule" });
  await expect(form.getByLabel("Rule name")).toHaveValue("Forward deliveries to Duc (copy)");
  await expect(form.locator("[data-not-copied]")).toHaveText("Not copied: forwarding to duc.pham@example.test. It stays in the original rule.");
  await expect(form.getByLabel("Condition", { exact: true })).toHaveValue("subject");
  await expect(form.getByLabel("Text", { exact: true })).toHaveValue("delivery");
  // The copy has no action yet: the form asks for one, as for any new rule.
  await form.getByRole("checkbox", { name: "Flag the message" }).check();
  await form.getByRole("button", { name: "OK" }).click();

  const list = page.getByRole("dialog", { name: "Rules" });
  await expect(list.locator("li[data-rule]").last()).toHaveAttribute("data-rule", "Forward deliveries to Duc (copy)");
  await list.getByRole("button", { name: "OK" }).click();
  const [[, , , rows]] = (await argsOf(page, "setRules")) as [number, string, string, { block: number | null; rule: { name: string; flag: boolean; conditions: unknown[] } | null }[]][];
  expect(rows).toHaveLength(5);
  expect(rows[1]).toEqual({ block: 2, enabled: true, rule: null });
  expect(rows[4]?.block).toBeNull();
  expect(rows[4]?.rule?.name).toBe("Forward deliveries to Duc (copy)");
  expect(rows[4]?.rule?.flag).toBe(true);
  expect(rows[4]?.rule?.conditions).toEqual([{ kind: "subject", text: "delivery" }]);
});

test("a rule with nothing a copy can keep offers no Duplicate; its Sieve text stays text", async ({ page }) => {
  await openRules(page);
  await ruleRow(page, "Away in December").getByRole("button", { name: "View Away in December" }).click();
  const view = page.getByRole("dialog", { name: "View rule" });
  await expect(view.locator("pre[data-sieve=conditions]")).toHaveText('currentdate :value "ge" "date" "2026-12-20"\ncurrentdate :value "le" "date" "2026-12-31"');
  // Untrusted text is shown as text, never as markup (invariant 7).
  await expect(view.locator("pre[data-sieve=actions]")).toContainText("<b>Not markup</b>");
  await expect(view.locator("pre[data-sieve=actions] b")).toHaveCount(0);
  await expect(view.getByRole("button", { name: "Duplicate as new rule" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(view).toBeHidden();

  // A rule that cannot be switched says so in its strip; its move can be copied.
  await ruleRow(page, "Customs notices").getByRole("button", { name: "View Customs notices" }).click();
  await expect(view.locator("[data-ro-strip]")).toContainText("You can move or delete this rule in the list.");
  await expect(view.locator("pre[data-sieve=conditions]")).toContainText("anyof (header :regex");
  await expect(view.getByText("All conditions must hold.")).toHaveCount(0);
  await expect(view.getByRole("radio", { name: "Move to folder: Warehouse" })).toBeChecked();
  await expect(view.getByRole("button", { name: "Duplicate as new rule" })).toBeVisible();
});

/* ---------- the form pattern of Account details ---------- */

async function withAccounts(page: Page) {
  await page.setViewportSize({ width: 1040, height: 760 });
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(() => {
    const list = [
      { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1, calendar: true, contacts: true },
      { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
      { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, colour: 4 },
      { id: 7, name: "Team Mailbox", username: "minh.tran@example.test", isDefault: false, parentId: 1, ownerEmail: "team@example.test" },
      { id: 50, name: "Public holidays", username: "", isDefault: false, colour: 5, mail: false, calendar: true, contacts: false, host: "calendars.example.test" },
    ];
    window.__nomailerStubOverrides = {
      listAccounts: () => list,
      listOutbox: (id: unknown) => (id === 1 ? [{ id: 9 }] : []),
      sharedWithMe: (id: unknown) =>
        id === 1
          ? [
              {
                accountId: 7,
                name: "Team Mailbox",
                ownerEmail: "team@example.test",
                folders: [{ name: "Inbox", preset: "editor" }],
                calendars: [{ name: "Team", preset: "reviewer" }],
                addressBooks: [],
              },
            ]
          : [],
      accountSettings: (id: unknown) => ({
        settings: {
          kind: id === 4 ? "pop3" : "jmap",
          server: id === 4 ? "" : "https://mail.example.test/jmap/session",
          username: "shop@example.test",
          email: "shop@example.test",
          incoming: { host: "pop.example.test", port: 995, security: "tls" },
          outgoing: { host: "smtp.example.test", port: 465, security: "tls" },
          leaveOnServer: false,
          leaveDays: 0,
        },
        kinds: ["jmap", "imap", "pop3"],
      }),
      testAccountSettings: () => ({
        servers: [{ role: "server", protocol: "JMAP", host: "mail.example.test", port: 443, security: "https", signedIn: true, kind: null, message: null }],
        verdict: "moved",
        movedBecause: "protocol",
        gained: ["Calendars", "Contacts"],
        lost: [],
        passed: true,
        pending: { kept: [], held: [], notMade: [], heldSends: 0, unconfirmedSends: 0 },
        localMail: { count: 4212, bytes: 1395864371, fromDownloads: true },
        storedBytes: 0,
        restartDownloads: false,
      }),
    };
  });
  await page.goto("/?window=settings#accounts");
}

/** Each label of the form sits in the 148 px column, left of its control. */
async function expectLabelColumn(form: Locator) {
  const labels = form.locator(".af-l");
  expect(await labels.count()).toBeGreaterThan(0);
  for (const label of await labels.all()) {
    if ((await label.innerText()).trim() === "") continue;
    const box = (await label.boundingBox())!;
    expect(Math.round(box.width)).toBe(148);
    const control = (await label.locator("+ .af-c").boundingBox())!;
    expect(control.x).toBeGreaterThanOrEqual(box.x + 148 + 15);
    expect(Math.abs(control.y - box.y)).toBeLessThan(2);
  }
}

/** The sheet's buttons: none in the body that commit, the footer's on the right. */
async function expectFooterButtons(sheet: Locator, names: string[]) {
  const foot = sheet.locator(".as-foot");
  await expect(foot.getByRole("button")).toHaveText(names);
  const footBox = (await foot.boundingBox())!;
  const last = (await foot.getByRole("button").last().boundingBox())!;
  expect(footBox.x + footBox.width - (last.x + last.width)).toBeLessThanOrEqual(24);
}

test("Sharing uses the label column; the note sits under the values", async ({ page }) => {
  await withAccounts(page);
  const sheet = await openDetails(page, "Work", "Sharing");
  const form = sheet.locator("[data-shared-with-me]");
  await expect(form.locator(".af-h")).toHaveText("Shared with you");
  await expect(form.locator(".af-h")).toHaveCSS("text-transform", "uppercase");
  await expect(form.locator("[data-shared-owner]")).toHaveText("Team Mailbox · team@example.test");
  await expect(form.locator(".af-l", { hasText: "Calendar “Team”" }).locator("+ .af-c")).toHaveText("Reviewer");
  await expect(form.locator("[data-shared-offline]")).toHaveText(
    "The owner manages access. It appears in the folder pane under this account, and Offline mail uses the settings of Work.",
  );
  await expectLabelColumn(form);
  await expectFooterButtons(sheet, ["Done"]);
  await shot(page, "acct-sheet-sharing");
});

test("Remove: the red button is in the footer, never in the body", async ({ page }) => {
  await withAccounts(page);
  const sheet = await openDetails(page, "Work", "Remove");
  await expect(sheet.getByRole("heading", { name: "Remove Work from this computer" })).toBeVisible();
  await expect(sheet.locator("[data-remove-tab]").getByRole("button")).toHaveCount(0);
  await expect(sheet.locator("[data-remove-tab] .af-help")).toHaveText("You can add the account again later; its mail is downloaded again.");
  await expectFooterButtons(sheet, ["Done", "Remove Work"]);
  await expect(sheet.locator(".as-foot")).toContainText("Nothing is removed until you press Remove Work.");
  await shot(page, "acct-sheet-remove");
  await sheet.getByRole("button", { name: "Remove Work" }).click();
  await expect.poll(() => argsOf(page, "removeAccount")).toEqual([[1]]);
});

test("Subscription: Change address… edits the field in place, Save address is in the footer", async ({ page }) => {
  await withAccounts(page);
  const sheet = await openDetails(page, "Public holidays", "Subscription");
  const form = sheet.locator("[data-subscription-form]");
  await expect(form.locator(".af-h")).toHaveText("Calendar");
  await expect(form.locator(".af-l")).toHaveText(["Source", "Address", "Refresh"]);
  await expectLabelColumn(form);
  await expectFooterButtons(sheet, ["Done"]);
  await sheet.getByRole("button", { name: "Change address…" }).click();
  const field = sheet.getByLabel("Calendar address");
  await expect(field).toBeFocused();
  await field.fill("https://calendars.example.test/public/holidays-2027.ics");
  const box = (await field.boundingBox())!;
  expect(Math.round(box.height)).toBe(30);
  expect(box.width).toBeLessThanOrEqual(360);
  await expect(form.locator(".af-help").first()).toHaveText(
    "NoMailer fetches it first and keeps it only if it is a calendar. The address is kept in the system keychain.",
  );
  await expectFooterButtons(sheet, ["Cancel", "Save address"]);
  await expectLabelColumn(form);
  await shot(page, "acct-sheet-subscription");
  await sheet.getByRole("button", { name: "Save address" }).click();
  await expect.poll(() => argsOf(page, "changeSubscriptionAddress")).toEqual([[50, "https://calendars.example.test/public/holidays-2027.ics"]]);
  await expectFooterButtons(sheet, ["Done"]);
});

test("Server switch: the choice for mail on this computer is a form row; Back and Switch in the footer", async ({ page }) => {
  await withAccounts(page);
  const sheet = await openDetails(page, "Harbor Shop", "Server");
  await sheet.getByLabel("Server type").selectOption("jmap");
  await sheet.getByLabel("Server address").fill("https://mail.example.test");
  await sheet.getByRole("button", { name: "Test" }).click();
  await sheet.getByRole("button", { name: "Save" }).click();
  const choice = sheet.locator("[data-local-choice]");
  await expect(choice.locator(".af-l")).toHaveText("Mail on this computer");
  await expect(choice.getByLabel('Keep it apart, in "On this computer"')).toBeChecked();
  await expectLabelColumn(choice);
  await expectFooterButtons(sheet, ["Back", "Switch and download"]);
  await shot(page, "acct-sheet-server-switch");
});
