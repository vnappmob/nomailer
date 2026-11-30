/**
 * Card ux-41, slice 2 (D51): Repair in Settings, Accounts; since card ux-65
 * "Check against published settings", a state of the Server tab. Discovery for
 * the account's address next to its current settings, the comparison, and
 * "Use these settings" opening the change form with the found values (the
 * user still tests and saves). Against the stub bridge, whose account 1 is
 * an IMAP account. See "Repair" in docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { openDetails } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function openRepair(page: Page) {
  await page.goto("/?window=settings#accounts");
  const sheet = await openDetails(page, undefined, "Server");
  await sheet.getByRole("button", { name: "Check against published settings" }).click();
  await expect(sheet.locator("[data-repair]")).toBeVisible();
  return sheet;
}

test("Repair shows the sign-in, the table with the differing rows marked, and Use these settings fills the form", async ({ page }) => {
  const sheet = await openRepair(page);
  await expect(sheet.locator("[data-repair-signin=ok]")).toContainText("Signed in with your current settings");
  await expect(sheet.locator("[data-repair-outcome=differs]")).toContainText("example.test publishes different settings.");
  await expect(sheet.locator("[data-repair-row=server]")).toHaveAttribute("data-differs", "true");
  await expect(sheet.locator("[data-repair-row=server]")).toContainText("imap.example.test");
  await expect(sheet.locator("[data-repair-row=server]")).toContainText("mail.example.test");
  await expect(sheet.locator("[data-repair-row=kind]")).toHaveAttribute("data-differs", "false");
  await expect(sheet.locator("[data-repair-row=outgoingSecurity]")).toContainText("587 · STARTTLS");
  await expect(sheet.locator("[data-repair-row=via]")).toContainText("autoconfig file of example.test");
  // Repair changes nothing and tests nothing by itself.
  expect(await argsOf(page, "repairAccount")).toEqual([[1]]);
  expect(await argsOf(page, "testAccountSettings")).toEqual([]);
  expect(await argsOf(page, "changeAccountSettings")).toEqual([]);

  await sheet.getByRole("button", { name: "Use these settings" }).click();
  const form = sheet;
  await expect(form.locator("[data-change-settings]")).toBeVisible();
  await expect(page.getByRole("group", { name: /^Incoming/ }).getByLabel("Host")).toHaveValue("mail.example.test");
  await expect(page.getByRole("group", { name: /^Outgoing/ }).getByLabel("Port")).toHaveValue("587");
  // The stored settings drive the hints, and Save still waits for a test.
  await expect(form.locator("[data-was=incoming]")).toHaveText("Was imap.example.test");
  await expect(form.getByRole("button", { name: "Save" })).toBeDisabled();
  expect(await argsOf(page, "testAccountSettings")).toEqual([]);
  await form.getByRole("button", { name: "Test" }).click();
  await expect(form.locator("[data-test-result=same]")).toBeVisible();
  const [[, tested]] = (await argsOf(page, "testAccountSettings")) as [[number, { incoming: { host: string } }]];
  expect(tested.incoming.host).toBe("mail.example.test");
});

test("a match, a JMAP offer and nothing found each say so", async ({ page }) => {
  const base = {
    address: "pilot@example.test",
    servers: [],
    signedIn: true,
    found: null,
    canUse: false,
    tried: [] as string[],
    rows: [],
  };
  const cases: [string, object, string, string | null][] = [
    ["match", { ...base, outcome: "match" }, "Your settings match what example.test publishes.", null],
    ["jmap", { ...base, outcome: "jmap" }, "example.test now offers a JMAP server.", null],
    ["none", { ...base, outcome: "none", tried: ["https://example.test/.well-known/jmap: not found"] }, "example.test publishes no settings.", "not found"],
  ];
  for (const [outcome, report, title, tried] of cases) {
    await page.addInitScript((r) => {
      window.__nomailerStubOverrides = { repairAccount: r };
    }, report);
    const sheet = await openRepair(page);
    await expect(sheet.locator(`[data-repair-outcome=${outcome}]`)).toContainText(title);
    await expect(sheet.getByRole("button", { name: /Use these settings|Switch to JMAP/ })).toHaveCount(0);
    // The way back to the form has the focus, so Escape and Tab stay in the sheet.
    await expect(sheet.getByRole("button", { name: "Server settings" })).toBeFocused();
    if (tried) await expect(sheet.locator("details")).toContainText(tried);
  }
});

test("settings of a type the account cannot change to are not offered", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      repairAccount: {
        address: "pilot@example.test",
        servers: [],
        signedIn: true,
        found: {
          settings: {
            kind: "pop3", server: "", username: "pilot@example.test", email: "pilot@example.test",
            incoming: { host: "pop.example.test", port: 995, security: "tls" },
            outgoing: { host: "smtp.example.test", port: 465, security: "tls" },
            leaveOnServer: true, leaveDays: 0,
          },
          via: "the autoconfig file of example.test",
        },
        canUse: false,
        tried: [],
        outcome: "differs",
        rows: [{ key: "kind", current: "IMAP", found: "POP3", differs: true }],
      },
    };
  });
  const sheet = await openRepair(page);
  await expect(sheet.locator("[data-repair-outcome=differs]")).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Use these settings" })).toHaveCount(0);
  // Escape goes back to the form, unchanged.
  await page.keyboard.press("Escape");
  await expect(sheet.locator("[data-repair]")).toHaveCount(0);
  await expect(page.getByRole("group", { name: /^Incoming/ }).getByLabel("Host")).toHaveValue("imap.example.test");
});

test("a failed sign-in with the current settings is shown with what to do, and Server settings goes back to the form", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      repairAccount: {
        address: "pilot@example.test",
        servers: [
          { role: "incoming", protocol: "IMAP", host: "imap.example.test", port: 993, security: "tls", signedIn: false, kind: "network", message: "Can't reach imap.example.test on port 993. Check the host name and port." },
        ],
        signedIn: false,
        found: null,
        canUse: false,
        tried: [],
        outcome: "none",
        rows: [],
      },
    };
  });
  const sheet = await openRepair(page);
  await expect(sheet.locator("[data-repair-signin=failed]")).toContainText("Signing in with your current settings fails");
  await expect(sheet.locator("[data-repair-signin=failed]")).toContainText("Can't reach imap.example.test on port 993");
  await sheet.getByRole("button", { name: "Server settings" }).click();
  await expect(sheet.locator("[data-change-settings]")).toBeVisible();
  await expect(page.getByRole("group", { name: /^Incoming/ }).getByLabel("Host")).toHaveValue("imap.example.test");
});

test("the Server tab links to the check, and a lookup that cannot run says why", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      repairAccount: () => {
        throw new Error("This account has no email address to look up. Use Change account settings instead.");
      },
    };
  });
  await page.goto("/?window=settings#server-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await sheet.getByRole("button", { name: "Check against published settings" }).click();
  await expect(sheet.getByRole("alert")).toContainText("no email address to look up");
  await sheet.getByRole("button", { name: "Server settings" }).click();
  await expect(sheet.locator("[data-repair]")).toHaveCount(0);
  await expect(page.locator("[role=dialog]")).toHaveCount(1);
});

test("the web client does not offer Repair", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubProps = { "settings.hidden": ["account-settings"] };
  });
  await page.goto("/?window=settings#accounts");
  const sheet = await openDetails(page, undefined, "Server");
  await expect(sheet.getByRole("button", { name: "Check against published settings" })).toHaveCount(0);
});
