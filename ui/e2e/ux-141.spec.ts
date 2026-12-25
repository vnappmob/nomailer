/**
 * Card ux-141: an email address clicked in a message opens New message. The
 * shell tells the window the address (`onMailAddress`), here through the
 * stub bridge; the core reads its fields, which its own tests cover.
 */
import { expect, test, type Page } from "@playwright/test";

const ADDRESS = "mailto:ann@example.test?subject=Plan&body=Hello%20Ann";
const FIELDS = { to: "ann@example.test", subject: "Plan" };

const emit = (page: Page, address: string) => page.evaluate((a) => window.__nomailerStub!.emit("onMailAddress", a), address);
const args = (page: Page, method: string) =>
  page.evaluate((m) => window.__nomailerStub!.calls.filter((c) => c.method === m).map((c) => c.args), method);

const accounts = [
  { id: 1, name: "Work", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
  { id: 2, name: "Home", username: "pilot@home.example.test", isDefault: false, calendar: true, contacts: true },
];

async function open(page: Page, overrides: Record<string, unknown> = {}, props: Record<string, unknown> = {}) {
  await page.addInitScript(
    ([o, p]) => {
      Object.assign(window, { __nomailerStubOverrides: o, __nomailerStubProps: p });
    },
    [overrides, props] as const,
  );
  await page.goto("/");
}

test("an address in a message opens a composer window with its fields, once for a double click", async ({ page }) => {
  await open(page, { listAccounts: accounts });
  await page.locator("button.row").nth(1).click();
  await expect(page.locator("article.reader")).toBeVisible();
  await emit(page, ADDRESS);
  await emit(page, ADDRESS);
  await expect.poll(async () => (await args(page, "openComposer")).length).toBe(1);
  // From the message's account: the window names the message, not an account.
  const [made] = await args(page, "createAddressDraft");
  expect(made).toEqual([ADDRESS, 12, null]);
  expect((await args(page, "createAddressDraft")).length).toBe(1);
  expect((await args(page, "saveDraft"))[0]![1]).toMatchObject(FIELDS);
  expect((await args(page, "openComposer"))[0]![1]).toBe("address");
  // The message stays, nothing is sent and nothing goes to another program.
  await expect(page.locator("article.reader")).toBeVisible();
  expect(await args(page, "sendDraft")).toEqual([]);
  expect(await args(page, "openMailAddress")).toEqual([]);
});

test("a click on an address of a text message goes the same way through the shell", async ({ page }) => {
  await open(page, {
    loadMessage: {
      subject: "Hi", from: [], to: [], cc: [], date: 1_700_000_000, text: "Write to ann@example.test", html: null,
      textSegments: [{ text: "Write to " }, { text: "ann@example.test", href: "mailto:ann@example.test" }],
      blockedRemote: 0, remotePolicy: "ask", attachments: [], links: [],
    },
  });
  await page.locator("button.row").first().click();
  await page.locator("article.reader pre.body").getByRole("link", { name: "ann@example.test" }).click();
  expect(await args(page, "followFrameLink")).toEqual([["mailto:ann@example.test"]]);
});

test("an opened message file writes from the default account", async ({ page }) => {
  const message = { subject: "Filed", from: [], to: [], cc: [], date: 1_700_000_000, text: "x", html: null, blockedRemote: 0, remotePolicy: "ask", attachments: [], links: [] };
  await open(page, {
    listAccounts: [{ ...accounts[0], isDefault: false }, { ...accounts[1], isDefault: true }],
    openEmlFile: { token: "eml-1", name: "filed.eml", size: 10, message },
  });
  await page.locator("button.row").first().click();
  await page.keyboard.press("ControlOrMeta+o");
  await expect(page.getByRole("dialog", { name: "Message file filed.eml" })).toBeVisible();
  await emit(page, ADDRESS);
  await expect.poll(() => args(page, "createAddressDraft")).toEqual([[ADDRESS, null, 2]]);
});

test("without an account the system's mail program takes the address", async ({ page }) => {
  await open(page, { listAccounts: [] });
  await expect.poll(() => page.evaluate(() => window.__nomailerStub!.listenerCount())).toBeGreaterThan(0);
  await expect
    .poll(async () => {
      await emit(page, "mailto:ann@example.test");
      return args(page, "openMailAddress");
    })
    .toContainEqual(["mailto:ann@example.test"]);
  expect(await args(page, "createAddressDraft")).toEqual([]);
});

test("a message window writes from its own message", async ({ page }) => {
  await page.goto("/?window=message&email=12");
  await expect(page.locator("article.reader")).toBeVisible();
  await emit(page, ADDRESS);
  await expect.poll(async () => (await args(page, "openComposer")).length).toBe(1);
  expect(await args(page, "createAddressDraft")).toEqual([[ADDRESS, 12, null]]);
});

test("the text of the address is text, with the signature below it", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listIdentities: [{ id: 1, name: "Pilot", email: "pilot@example.test", htmlSignature: "<p>Pilot Example</p>", replySignature: null }],
      loadDraft: {
        id: 5, accountId: 1, identityId: 1, to: "ann@example.test", cc: "", bcc: "", subject: "Plan",
        bodyHtml: "<p>&lt;b&gt;Hello&lt;/b&gt; Ann</p>", isReply: false, attachments: [], sending: false,
      },
    };
  });
  await page.goto("/?window=composer&draft=5&open=address");
  const editor = page.locator(".ProseMirror").first();
  await expect(editor).toContainText("<b>Hello</b> Ann");
  await expect(editor).toContainText("Pilot Example");
  const text = await editor.innerText();
  expect(text.indexOf("Hello")).toBeLessThan(text.indexOf("Pilot Example"));
});

test("a client without composer windows opens the message in the page", async ({ page }) => {
  await open(page, {}, { hasComposerWindow: false });
  await page.locator("button.row").first().click();
  await emit(page, ADDRESS);
  await expect(page.locator(".ProseMirror").first()).toContainText("Hello Ann");
  await expect(page.getByLabel("Subject").first()).toHaveValue("Plan");
});

for (const [where, framesOpenMailAddresses, sandbox] of [
  ["the desktop app on macOS", true, "allow-same-origin allow-top-navigation-to-custom-protocols"],
  ["Windows, Linux and the web client", false, "allow-same-origin"],
] as const) {
  test(`the sandbox of the message frames: ${where}`, async ({ page }) => {
    const html = "<!doctype html><p>Hello</p>";
    await open(
      page,
      { loadMessage: { subject: "Hi", from: [], to: [], cc: [], date: 1_700_000_000, text: null, html, blockedRemote: 0, remotePolicy: "ask", attachments: [], links: [] } },
      { framesOpenMailAddresses },
    );
    await page.locator("button.row").first().click();
    await expect(page.locator("article.reader iframe.body").first()).toHaveAttribute("sandbox", sandbox);
    await page.locator("button.row").nth(1).click({ modifiers: ["ControlOrMeta"] });
    await expect(page.locator("iframe.body")).toHaveCount(1);
    await expect(page.locator("iframe.body")).toHaveAttribute("sandbox", sandbox);
  });
}
