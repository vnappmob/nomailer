/**
 * Card ux-72, against the stub bridge with synthetic data: the Server tab of
 * Account details shows a passed test, a failed test, a saved result and a
 * sign-in error as one result block pinned to the bottom of the tab (design
 * reference `settings-acct-sheet-server-test`, `-server-test-fail` and
 * `-signin-error`).
 */
import { expect, test, type Page } from "@playwright/test";
import { openDetails } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function withAccounts(page: Page) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(() => {
    const list = [
      { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1, calendar: true, contacts: true },
      { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
    ];
    const w = window as unknown as { __kind: string | null };
    w.__kind = null;
    window.__nomailerStubOverrides = {
      listAccounts: () => list,
      // `__kind` names how the outgoing server fails; null passes.
      testAccountSettings: (
        _id: unknown,
        s: { incoming: { host: string; port: number; security: string }; outgoing: { host: string; port: number; security: string } },
      ) => {
        const kind = w.__kind;
        return {
          servers: [
            { role: "incoming", protocol: "IMAP", ...s.incoming, signedIn: true, kind: null, message: null },
            { role: "outgoing", protocol: "SMTP", ...s.outgoing, signedIn: kind === null, kind, message: kind === null ? null : "The SMTP server did not accept the connection." },
          ],
          verdict: kind === null ? "same" : null,
          movedBecause: null,
          gained: [],
          lost: [],
          passed: kind === null,
        };
      },
      changeAccountSettings: () => ({ saved: true, report: null }),
    };
  });
}

const sheetOf = (page: Page) => page.getByRole("dialog", { name: "Account details" });
const host = (page: Page, which: "Incoming" | "Outgoing") => page.getByRole("group", { name: new RegExp(`^${which}`) }).getByLabel("Host");

test("ux-72: a passed test is pinned below the form; Save turns it into the saved line; an edit clears it", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Personal", "Server");
  const foot = sheet.locator(".as-foot");
  await host(page, "Incoming").fill("mail.example.test");
  await foot.getByRole("button", { name: "Test" }).click();
  const result = sheet.locator("[data-test-result=same]");
  await expect(result).toContainText("Signed in to both servers");
  await expect(result).toContainText("Same mailbox.");
  // Pinned: outside the scrolling form, directly above the footer.
  await expect(sheet.locator(".as-scroll [data-test-result]")).toHaveCount(0);
  const r = (await result.boundingBox())!;
  const f = (await foot.boundingBox())!;
  expect(r.y + r.height).toBeLessThanOrEqual(f.y + 1);
  expect(f.y - (r.y + r.height)).toBeLessThan(40);
  await foot.getByRole("button", { name: "Save" }).click();
  await expect(sheet.locator("[data-settings-note]")).toHaveText("The server settings of Personal were saved.");
  await expect(foot.getByRole("button")).toHaveText(["Done"]);
  expect(await argsOf(page, "changeAccountSettings")).toHaveLength(1);
  // The result does not survive the next edit, and Save is off until a new test.
  await host(page, "Incoming").fill("other.example.test");
  await expect(sheet.locator("[data-settings-note]")).toHaveCount(0);
  await foot.getByRole("button", { name: "Test" }).click();
  await expect(sheet.locator("[data-test-result=same]")).toBeVisible();
  await host(page, "Incoming").fill("third.example.test");
  await expect(sheet.locator("[data-test-result]")).toHaveCount(0);
  await expect(foot.getByRole("button", { name: "Save" })).toBeDisabled();
});

for (const [kind, marked] of [
  ["auth", ["Password"]],
  ["network", ["Host", "Port"]],
  ["tls", ["Security", "Port"]],
  ["server", []],
] as const) {
  test(`ux-72: a failed test (${kind}) is a red pinned block with the field outlined`, async ({ page }) => {
    await withAccounts(page);
    await page.goto("/?window=settings&page=accounts");
    const sheet = await openDetails(page, "Personal", "Server");
    const foot = sheet.locator(".as-foot");
    await page.evaluate((k) => ((window as unknown as { __kind: string }).__kind = k), kind);
    await host(page, "Incoming").fill("mail.example.test");
    await foot.getByRole("button", { name: "Test" }).click();
    const result = sheet.locator("[data-test-result=failed]");
    await expect(result).toContainText("Couldn't sign in to the SMTP server");
    const out = sheet.getByRole("group", { name: /^Outgoing/ });
    for (const name of ["Host", "Port", "Security"]) {
      const invalid = await out.getByLabel(name).getAttribute("aria-invalid");
      expect(invalid === "true", `${name} for ${kind}`).toBe(marked.includes(name as never));
    }
    if (kind === "auth") await expect(sheet.getByLabel("Password")).toHaveAttribute("aria-invalid", "true");
    await expect(foot.getByRole("button", { name: "Save" })).toBeDisabled();
    await expect(sheet.getByRole("button", { name: /Save anyway/ })).toHaveCount(0);
    expect(await argsOf(page, "changeAccountSettings")).toEqual([]);
  });
}

test("ux-72: a sign-in error opens on Server with the password first and the error pinned", async ({ page }) => {
  await withAccounts(page);
  await page.addInitScript(() => {
    (window.__nomailerStubOverrides as Record<string, unknown>).updatePassword = (_id: unknown, password: unknown) => {
      if (password !== "right") throw { kind: "auth", message: "Refused." };
    };
  });
  await page.goto("/?window=settings#password-2");
  const sheet = sheetOf(page);
  await expect(sheet.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  await expect(sheet.locator("[data-signin-banner]")).toHaveCount(0);
  const err = sheet.locator("[data-signin-error]");
  await expect(err).toContainText("Couldn't sign in to the IMAP server");
  await expect(err).toContainText("Not tried");
  await expect(sheet.locator(".as-scroll [data-signin-error]")).toHaveCount(0);
  // Password sits directly under the summary line, with focus and a red outline.
  await expect(sheet.locator("[data-change-settings] .af-h").first()).toHaveText("Sign-in");
  const field = sheet.getByLabel("Password");
  await expect(field).toBeFocused();
  await expect(field).toHaveAttribute("aria-invalid", "true");
  const foot = sheet.locator(".as-foot");
  await expect(foot.getByRole("button")).toHaveText(["Test and save password", "Done"]);
  await expect(foot.getByRole("button", { name: "Test and save password" })).toBeDisabled();
  // A refused password updates the block in place; typing clears the outline, not the block.
  await field.fill("wrong");
  await expect(field).toHaveAttribute("aria-invalid", "false");
  await expect(err).toBeVisible();
  await foot.getByRole("button", { name: "Test and save password" }).click();
  await expect(err).toContainText("did not accept this password");
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await field.fill("right");
  await foot.getByRole("button", { name: "Test and save password" }).click();
  await expect(sheet.locator("[data-settings-note]")).toHaveText("Signed in. The password of Personal was saved.");
  await expect(err).toHaveCount(0);
});
