/**
 * Card p2-auto-01: account setup from an autoconfig file, checked in WebKit
 * against the stub bridge. The "Mail server found" step names autoconfig and
 * signs in with the file's user name; when nothing is found, the IMAP and
 * SMTP fields open with guessed host names marked as guesses.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

async function argsOf(page: Page, method: string): Promise<unknown[][]> {
  return page.evaluate(
    (m) => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m).map((c) => c.args),
    method,
  );
}

async function openForm(page: Page) {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByLabel("Email address").fill("someone@example.test");
  await page.getByLabel("Password").fill("synthetic");
  await page.getByRole("button", { name: "Continue" }).click();
}

test("settings from an autoconfig file are shown and confirmed", async ({ page }) => {
  const sessionUrl =
    "pop3s://pop.example.test:995/?smtp=submission://smtp.example.test:587&address=someone%40example.test&leave=forever";
  await page.addInitScript((url) => {
    window.__nomailerStubOverrides = {
      discoverServer: () => ({
        sessionUrl: url,
        host: "pop.example.test",
        via: "your email domain's autoconfig file",
        protocol: "pop3",
        username: "someone",
        servers: [
          { role: "pop3", host: "pop.example.test", port: 995, security: "tls" },
          { role: "smtp", host: "smtp.example.test", port: 587, security: "starttls" },
        ],
      }),
    };
  }, sessionUrl);
  await openForm(page);
  const found = page.getByRole("region", { name: "Server found for someone@example.test" });
  await expect(found.getByText("We found pop.example.test")).toBeVisible();
  await expect(found.getByText(/POP3 \+ SMTP server for someone@example.test/)).toBeVisible();
  await expect(found.getByText("Your email domain's autoconfig file")).toBeVisible();
  await expect(found.getByText("Incoming (POP3): pop.example.test:995")).toBeVisible();
  await expect(found.getByText("Encrypted: TLS (POP3), STARTTLS (SMTP)")).toBeVisible();
  // Discovery got only the address; the password goes with Connect.
  const [discover] = await argsOf(page, "discoverServer");
  expect(discover).toEqual(["someone@example.test"]);
  expect(await calls(page)).not.toContain("addAccount");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect.poll(() => calls(page)).toContain("addAccount");
  const [add] = await argsOf(page, "addAccount");
  expect(add).toEqual([sessionUrl, "someone", "synthetic"]);
});

test("when nothing is found, the manual form opens with marked guesses", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      discoverServer: () => {
        throw new Error("No mail server was found for this address. Tried: (synthetic)");
      },
    };
  });
  await openForm(page);
  await expect(page.getByRole("alert")).toContainText("No mail server was found");
  await expect(page.getByRole("radio", { name: "IMAP and SMTP servers" })).toBeChecked();
  const imapHost = page.getByRole("textbox", { name: /Host/ }).first();
  const smtpHost = page.getByRole("textbox", { name: /Host/ }).nth(1);
  await expect(imapHost).toHaveValue("imap.example.test");
  await expect(smtpHost).toHaveValue("smtp.example.test");
  await expect(page.locator(".guess-tag")).toHaveCount(2);
  await expect(page.getByText(/host names marked "Guess" come from your\s+address/)).toBeVisible();
  await expect(imapHost).toHaveAccessibleDescription(/may be wrong/);
  // Nothing was connected to.
  expect(await calls(page)).not.toContain("addImapAccount");

  // A corrected host loses its mark; the other keeps it.
  await imapHost.fill("mail.example.test");
  await expect(page.locator(".guess-tag")).toHaveCount(1);
  await smtpHost.fill("out.example.test");
  await expect(page.locator(".guess-tag")).toHaveCount(0);
  await expect(page.getByText(/host names marked "Guess"/)).toHaveCount(0);

  await page.getByRole("button", { name: "Continue" }).click();
  await expect.poll(() => calls(page)).toContain("addImapAccount");
  const [add] = await argsOf(page, "addImapAccount");
  expect(add?.[0]).toMatchObject({ imapHost: "mail.example.test", smtpHost: "out.example.test" });
});
