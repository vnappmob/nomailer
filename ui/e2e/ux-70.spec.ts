/**
 * Card ux-70, against the stub bridge with synthetic data: the General and
 * Server tabs of Account details in the form pattern (design reference
 * `settings-acct-sheet-general`, `-server`, `-password`, `-unsaved`; the
 * test, test-fail and sign-in-error states keep what they looked like). The
 * Offline mail tab is gone: its settings are a group of General. The
 * quota toggle is covered by ux-71.spec.ts.
 *
 * `NOMAILER_E2E_SHOTS=<dir>` keeps a screenshot of each screen there.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDetails } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const env = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env;
const shot = (page: Page, name: string) => page.screenshot({ animations: "disabled", path: `${env.NOMAILER_E2E_SHOTS ?? "test-results"}/ux-70-${name}.png` });

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const OFFLINE = {
  kind: "offline",
  windowMonths: 3,
  cacheMb: 2048,
  bodyBytes: 640 * 1024 * 1024,
  searchBytes: 85 * 1024 * 1024,
  stored: 12480,
  total: 18230,
  complete: false,
  state: "downloading",
  slow: false,
  cutAt: null,
  serverSearch: true,
};

async function withAccounts(page: Page, overrides: Record<string, unknown> = {}) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(
    ([extra]) => {
      type A = { id: number; name: string; username: string; isDefault: boolean; colour: number; mail?: boolean; calendar?: boolean; contacts?: boolean; host?: string };
      const list: A[] = [
        { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1, calendar: true, contacts: true },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
        { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, colour: 4 },
        { id: 50, name: "Public holidays", username: "", isDefault: false, colour: 5, mail: false, calendar: true, contacts: false, host: "calendars.example.test" },
      ];
      window.__nomailerStubOverrides = {
        listAccounts: () => list,
        offlineMail: {
          kind: "offline",
          windowMonths: 3,
          cacheMb: 2048,
          bodyBytes: 640 * 1024 * 1024,
          searchBytes: 85 * 1024 * 1024,
          stored: 12480,
          total: 18230,
          complete: false,
          state: "downloading",
          slow: false,
          cutAt: null,
          serverSearch: true,
        },
        accountQuota: { used: 6_900_000_000, limit: 9_300_000_000, percent: 74, level: "ok" },
        ...(extra as Record<string, unknown>),
      };
    },
    [overrides],
  );
}

/** Each account has its own stored settings: Work is JMAP, Personal IMAP, Harbor Shop POP3. */
async function withServerForms(page: Page) {
  await page.addInitScript(() => {
    const base = { username: "pilot@example.test", email: "pilot@example.test", leaveOnServer: true, leaveDays: 14 };
    const overrides = window.__nomailerStubOverrides as Record<string, unknown>;
    overrides.accountSettings = (id: unknown) =>
      id === 1
        ? { settings: { ...base, kind: "jmap", server: "https://mail.example.test/jmap/session", username: "minh.tran@example.test" }, kinds: ["jmap", "imap"] }
        : id === 4
          ? {
              settings: {
                ...base,
                kind: "pop3",
                server: "",
                incoming: { host: "pop.example.test", port: 995, security: "tls" },
                outgoing: { host: "smtp.example.test", port: 465, security: "tls" },
              },
              kinds: ["jmap", "imap", "pop3"],
            }
          : {
              settings: {
                ...base,
                kind: "imap",
                server: "",
                leaveOnServer: false,
                incoming: { host: "imap.example.test", port: 993, security: "tls" },
                outgoing: { host: "smtp.example.test", port: 465, security: "tls" },
              },
              kinds: ["jmap", "imap"],
            };
  });
}

const sheetOf = (page: Page) => page.getByRole("dialog", { name: "Account details" });
const host = (page: Page, which: "Incoming" | "Outgoing") => page.getByRole("group", { name: new RegExp(`^${which}`) }).getByLabel("Host");

/** The x position and width of an element, for checking the label column. */
async function box(l: Locator) {
  const b = await l.boundingBox();
  if (!b) throw new Error("not visible");
  return b;
}

test("ux-70: General is a form with Name, Colour, Default, Mailbox and Offline mail, and there is no Offline mail tab", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Work");
  await expect(sheet.getByRole("tab")).toHaveText(["General", "Server", "Remove"]);
  const form = sheet.locator("[data-general-form]");
  await expect(form.locator(".af-h")).toHaveText(["Mailbox", "Offline mail"]);
  await expect(form.locator(".af-l")).toHaveText([
    "Name",
    "Colour",
    "Default account",
    "Space on the server",
    "Folder pane",
    "Message contents",
    "Storage limit",
    "Message list",
  ]);
  // One label column: every control starts at the same x, to the right of the 148 px labels.
  const name = await box(sheet.getByLabel("Account name", { exact: true }));
  const limit = await box(sheet.getByLabel("Storage limit"));
  const label = await box(form.locator(".af-l").first());
  expect(Math.round(label.width)).toBe(148);
  expect(Math.round(name.x)).toBe(Math.round(limit.x));
  expect(name.x).toBeGreaterThan(label.x + 148);
  // The server's space, as the mockup writes it.
  await expect(sheet.locator("[data-quota-account]")).toContainText("6.4 GB of 8.7 GB (74%)");
  await expect(sheet.locator("[data-quota-account]").getByRole("progressbar")).toHaveAttribute("aria-valuenow", "74");
  // The offline settings of the old tab, with their data attributes.
  const group = sheet.getByRole("group", { name: /^Offline mail/ });
  await expect(group.getByLabel("Message contents")).toHaveValue("3");
  await expect(group.getByLabel("Storage limit")).toHaveValue("2048");
  await expect(group.locator("[data-offline-usage]")).toHaveText("640 MB of 2 GB used");
  await expect(group.locator("[data-offline-index]")).toContainText("Search index: 85 MB");
  await expect(group.locator("[data-offline-status]")).toContainText("12,480 of 18,230");
  await expect(sheet.locator(".as-foot").getByRole("button")).toHaveText(["Done"]);
  await shot(page, "general");

  await group.getByLabel("Message contents").selectOption("6");
  await group.getByLabel("Storage limit").selectOption("none");
  await expect.poll(() => argsOf(page, "setBodyPolicy")).toEqual([
    [1, 6, 2048],
    // The stub answers with the same offline mail each time, so the window shown is still 3 months.
    [1, 3, null],
  ]);
});

test("ux-70: no quota from the server says so; POP3 keeps everything; a subscription has neither group", async ({ page }) => {
  await withAccounts(page, { accountQuota: null });
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Work");
  await expect(sheet.locator("[data-quota-account]")).toHaveText("Not reported by the server");
  await expect(sheet.getByRole("switch", { name: "Show mailbox space under the account name" })).toBeDisabled();
  await expect(sheet.locator("[data-quota-line-help]")).toHaveText("The server does not report mailbox space.");
  await page.keyboard.press("Escape");

  // A calendar subscription: Name and Colour only.
  const sub = await openDetails(page, "Public holidays");
  await expect(sub.locator("[data-general-form] .af-h")).toHaveCount(0);
  await expect(sub.getByRole("tab")).toHaveText(["General", "Subscription", "Remove"]);
  await page.keyboard.press("Escape");
});

test("p5-11: a server that offers quota but sets no limit says so; the switch is off with its own help", async ({ page }) => {
  await withAccounts(page, { accountQuota: { unlimited: true } });
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Work");
  const row = sheet.locator("[data-quota-account]");
  await expect(row).toHaveText("No limit set on the server");
  await expect(row).toHaveAttribute("data-quota", "unlimited");
  await expect(sheet.getByRole("switch", { name: "Show mailbox space under the account name" })).toBeDisabled();
  await expect(sheet.locator("[data-quota-line-help]")).toHaveText("This mailbox has no limit on the server.");
  await shot(page, "no-limit");
});

test("ux-70: a POP3 account's Offline mail group is one line", async ({ page }) => {
  await withAccounts(page, { offlineMail: { ...OFFLINE, kind: "downloads" } });
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Harbor Shop");
  const group = sheet.getByRole("group", { name: /^Offline mail/ });
  await expect(group).toContainText("All mail is kept on this computer");
  await expect(group).toContainText("POP3 downloads every message, so there is no download window or storage limit.");
  await expect(sheet.getByLabel("Storage limit")).toHaveCount(0);
  await expect(sheet.getByRole("tab", { name: "Offline mail" })).toHaveCount(0);
});

test("ux-70: Server is a form: type, host, port and security on one row, a Sign-in group, footer buttons", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Personal", "Server");
  const form = sheet.locator("[data-change-settings]");
  await expect(form.locator(".af-h")).toHaveText(["Incoming (IMAP)", "Outgoing (SMTP)", "Sign-in"]);
  await expect(form.locator(".af-l")).toHaveText(["Server type", "Server", "Server", "Sending address", "User name", "Password"]);
  // Host, port and security are on one row.
  const incoming = page.getByRole("group", { name: /^Incoming/ });
  const h = await box(incoming.getByLabel("Host"));
  const p = await box(incoming.getByLabel("Port"));
  const s = await box(incoming.getByLabel("Security"));
  expect(Math.abs(h.y - p.y)).toBeLessThan(2);
  expect(Math.abs(h.y - s.y)).toBeLessThan(2);
  expect(h.x + h.width).toBeLessThanOrEqual(p.x + 1);
  expect(p.x + p.width).toBeLessThanOrEqual(s.x + 1);
  // The label column is the same as General's, and the controls share one left edge.
  const kind = await box(sheet.getByLabel("Server type"));
  const user = await box(sheet.getByLabel("User name"));
  expect(Math.round(kind.x)).toBe(Math.round(h.x));
  expect(Math.round(kind.x)).toBe(Math.round(user.x));
  await expect(sheet.getByLabel("Password")).toHaveAttribute("placeholder", "Leave empty to keep the saved password");
  const foot = sheet.locator(".as-foot");
  await expect(foot.getByRole("button")).toHaveText(["Done"]);
  await shot(page, "server");

  // An edit: Discard changes, Test, Save in the footer (Save off until a test passes).
  await host(page, "Incoming").fill("mail.example.test");
  await expect(foot.getByRole("button")).toHaveText(["Discard changes", "Test", "Save"]);
  await expect(foot.getByRole("button", { name: "Save" })).toBeDisabled();
  await expect(foot).toContainText("Test the new settings before saving.");
  await expect(sheet.locator("[data-was=incoming]")).toHaveText("Was imap.example.test");
  await foot.getByRole("button", { name: "Test" }).click();
  await expect(sheet.locator("[data-test-result=same]")).toContainText("Signed in to both servers");
  await expect(foot.getByRole("button", { name: "Save" })).toBeEnabled();
  await shot(page, "server-test");
  await foot.getByRole("button", { name: "Save" }).click();
  await expect(sheet.locator("[data-settings-note]")).toContainText("The server settings of Personal were saved.");
  const saved = await argsOf(page, "changeAccountSettings");
  expect(saved).toHaveLength(1);
  expect(saved[0]![1]).toMatchObject({ incoming: { host: "mail.example.test", port: 993, security: "tls" } });
});

test("ux-70: a JMAP account's Server tab has the address and the Sign-in group", async ({ page }) => {
  await withAccounts(page);
  await withServerForms(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Work", "Server");
  const form = sheet.locator("[data-change-settings]");
  await expect(form.locator(".af-h")).toHaveText(["Sign-in"]);
  await expect(form.locator(".af-l")).toHaveText(["Server type", "Server address", "User name", "Password"]);
  await expect(sheet.getByLabel("Server address")).toBeVisible();
  await expect(sheet).toContainText("Only secure addresses that start with https:// are accepted.");
  await sheet.getByLabel("Password").fill("typed-secret");
  const foot = sheet.locator(".as-foot");
  await expect(foot).toContainText("Only the password changed.");
  await expect(foot.getByRole("button")).toHaveText(["Discard changes", "Test and save password"]);
  await shot(page, "password");
  await foot.getByRole("button", { name: "Test and save password" }).click();
  await expect(sheet.locator("#as-pw-note")).toHaveText("Password saved.");
  expect(await argsOf(page, "updatePassword")).toEqual([[1, "typed-secret"]]);
});

test("ux-70: a failed test, Check against published settings and the unsaved bar still work", async ({ page }) => {
  await withAccounts(page);
  await page.addInitScript(() => {
    (window.__nomailerStubOverrides as Record<string, unknown>).testAccountSettings = (
      _id: unknown,
      s: { incoming: { host: string; port: number; security: string }; outgoing: { host: string; port: number; security: string } },
    ) => ({
      servers: [
        { role: "incoming", protocol: "IMAP", ...s.incoming, signedIn: true, kind: null, message: null },
        { role: "outgoing", protocol: "SMTP", ...s.outgoing, signedIn: false, kind: "auth", message: "The SMTP server refused the user name or password." },
      ],
      verdict: null,
      movedBecause: null,
      gained: [],
      lost: [],
      passed: false,
    });
  });
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Personal", "Server");
  const foot = sheet.locator(".as-foot");
  await host(page, "Incoming").fill("mail.example.test");
  await sheet.getByLabel("Password").fill("typed-secret");
  await foot.getByRole("button", { name: "Test" }).click();
  const result = sheet.locator("[data-test-result=failed]");
  await expect(result).toContainText("Couldn't sign in to the SMTP server");
  await expect(sheet.getByLabel("Password")).toHaveAttribute("aria-invalid", "true");
  await expect(foot.getByRole("button", { name: "Save" })).toBeDisabled();
  await expect(foot).toContainText("Your account keeps its current settings.");
  await shot(page, "server-test-fail");

  // Leaving the tab with edits: the bar in the footer, no dialog.
  await sheet.getByRole("tab", { name: "General" }).click();
  const bar = sheet.locator("[data-unsaved-bar]");
  await expect(bar).toContainText("The server settings have changes that are not saved.");
  await expect(bar.getByRole("button", { name: "Keep editing" })).toBeFocused();
  await expect(page.locator("[role=dialog], [role=alertdialog]")).toHaveCount(1);
  await shot(page, "unsaved");
  await bar.getByRole("button", { name: "Keep editing" }).click();
  await expect(bar).toHaveCount(0);
  await foot.getByRole("button", { name: "Discard changes" }).click();
  await expect(host(page, "Incoming")).toHaveValue("imap.example.test");

  // Check against published settings is still a state of the tab, with its way back.
  await sheet.getByRole("button", { name: "Check against published settings" }).click();
  await expect(sheet.locator("[data-back-to-form]")).toBeVisible();
  await expect(sheet.getByRole("table")).toBeVisible();
  await sheet.locator("[data-back-to-form]").click();
  await expect(host(page, "Incoming")).toBeVisible();
});

test("ux-70: the sign-in error state shows the pinned error and puts the Sign-in group first", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings#password-2");
  const sheet = sheetOf(page);
  await expect(sheet).toBeVisible();
  await expect(sheet.locator("[data-signin-error]")).toContainText("Couldn't sign in to the IMAP server");
  const form = sheet.locator("[data-change-settings]");
  await expect(form.locator(".af-h").first()).toHaveText("Sign-in");
  await expect(sheet.getByLabel("Password")).toBeFocused();
  await shot(page, "signin-error");
});

test("ux-70: the POP3 server form keeps leave on server and its days", async ({ page }) => {
  await withAccounts(page);
  await withServerForms(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Harbor Shop", "Server");
  const form = sheet.locator("[data-change-settings]");
  await expect(form.locator(".af-h")).toHaveText(["Incoming (POP3)", "Outgoing (SMTP)", "Sign-in"]);
  const leave = sheet.getByLabel("Leave messages on the server");
  await expect(leave).toBeChecked();
  await expect(sheet.getByLabel("Delete after")).toHaveValue("14");
  await leave.uncheck();
  await expect(sheet.getByLabel("Delete after")).toHaveCount(0);
  await shot(page, "server-pop3");
});
