/**
 * Card ux-10: the composer's From lists the identities of every account,
 * grouped by account, and choosing one of another account moves the draft
 * there ("Sending from another account" in docs/02-architecture.md). Checked
 * in the composer window, the inline reply and the web client's floating
 * panel, with two accounts in the stub bridge.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** Two accounts: the stub's own (identity 1) and Work (identities 2 and 3). */
async function twoAccounts(page: Page, refuseMove = false) {
  await page.addInitScript((refuse) => {
    const identity = (id: number, name: string, email: string) => ({ id, name, email, htmlSignature: "", replySignature: null });
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
        { id: 2, name: "Work", username: "pilot@work.example.test", isDefault: false },
      ],
      listIdentities: (accountId: unknown) =>
        accountId === 2
          ? [identity(2, "Pilot", "pilot@work.example.test"), identity(3, "Sales", "sales@work.example.test")]
          : [identity(1, "Pilot", "pilot@example.test")],
      // Functions cannot be passed into an init script, so the refusal is built here.
      ...(refuse
        ? {
            moveDraft: () => {
              throw { kind: "store", message: "the message is already being sent" };
            },
          }
        : {}),
    };
  }, refuseMove);
}

async function fromOptions(page: Page, select: string) {
  return page.evaluate((sel) => {
    const el = document.querySelector(sel) as HTMLSelectElement;
    return [...el.querySelectorAll("optgroup")].map((g) => [g.label, [...g.querySelectorAll("option")].map((o) => o.textContent?.trim())]);
  }, select);
}

test("the composer window groups From by account and moves the draft to the account chosen", async ({ page }) => {
  await twoAccounts(page);
  await page.goto("/?window=composer&draft=100");
  const from = page.locator("#compose-from");
  await expect(from).toBeVisible();
  expect(await fromOptions(page, "#compose-from")).toEqual([
    ["Test account", ["Pilot <pilot@example.test>"]],
    ["Work", ["Pilot <pilot@work.example.test>", "Sales <sales@work.example.test>"]],
  ]);
  await expect(from).toHaveValue("i:1");

  await page.locator("#compose-subject").fill("Quarterly numbers");
  await from.selectOption({ label: "Sales <sales@work.example.test>" });
  await expect.poll(() => argsOf(page, "moveDraft")).toHaveLength(1);
  const [moved] = await argsOf(page, "moveDraft");
  expect(moved?.[0]).toBe(100);
  expect(moved?.[1]).toBe(2);
  // What was typed goes with the move.
  expect(moved?.[2]).toMatchObject({ identityId: 3, subject: "Quarterly numbers" });
  await expect(from).toBeEnabled();
  await expect(from).toHaveValue("i:3");

  // Suggestions now come from the new account.
  await page.locator("#compose-to").fill("av");
  await expect.poll(async () => (await argsOf(page, "suggestRecipients")).at(-1)?.[0]).toBe(2);
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");

  // Send uses the moved draft, not the old one.
  await page.getByRole("button", { name: /^Send/ }).click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const [sent] = await argsOf(page, "sendDraft");
  expect(sent?.[0]).not.toBe(100);
  expect(sent?.[1]).toMatchObject({ identityId: 3 });
  expect(await argsOf(page, "saveDraft")).toEqual([]);
});

test("a refused move puts From back and says why", async ({ page }) => {
  await twoAccounts(page, true);
  await page.goto("/?window=composer&draft=100");
  const from = page.locator("#compose-from");
  await expect(from).toHaveValue("i:1");
  await from.selectOption({ label: "Pilot <pilot@work.example.test>" });
  await expect(page.getByRole("alert")).toContainText("was not moved");
  await expect(from).toHaveValue("i:1");
  await expect(from).toBeEnabled();
});

test("with one account the list is flat", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator("#compose-from")).toBeVisible();
  expect(await fromOptions(page, "#compose-from")).toEqual([]);
  await expect(page.locator("#compose-from option")).toHaveText(["Pilot <pilot@example.test>"]);
});

test("an inline reply starts on the message's account, can move, and pops out the moved draft", async ({ page }) => {
  await twoAccounts(page);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: /^Reply$/ }).first().click();
  const from = page.locator("section.composer #compose-from");
  await expect(from).toHaveValue("i:1");
  await from.selectOption({ label: "Pilot <pilot@work.example.test>" });
  await expect.poll(() => argsOf(page, "moveDraft")).toHaveLength(1);
  const [moved] = await argsOf(page, "moveDraft");
  await expect(from).toBeEnabled();
  await page.getByRole("button", { name: /Pop out/ }).click();
  await expect.poll(() => argsOf(page, "openComposer")).toHaveLength(1);
  const [opened] = await argsOf(page, "openComposer");
  expect(opened?.[0]).not.toBe(moved?.[0]);
  expect(typeof opened?.[0]).toBe("number");
});

test("the web client's floating panel moves the draft too", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubProps = { hasComposerWindow: false };
  });
  await twoAccounts(page);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.getByRole("button", { name: "New message" }).first().click();
  const panel = page.getByRole("dialog").last();
  const from = panel.locator("select").first();
  await expect(from).toHaveValue("i:1");
  await from.selectOption({ label: "Pilot <pilot@work.example.test>" });
  await expect.poll(() => argsOf(page, "moveDraft")).toHaveLength(1);
  await expect(from).toBeEnabled();
  await panel.locator("input").first().fill("avery@example.test");
  await panel.locator("input").first().press("Enter");
  await panel.getByRole("button", { name: /^Send/ }).click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const [[movedFrom]] = await argsOf(page, "moveDraft");
  const [[sentId]] = await argsOf(page, "sendDraft");
  expect(sentId).not.toBe(movedFrom);
});
