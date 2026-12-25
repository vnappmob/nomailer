/**
 * Card ux-140: web and email addresses written as plain text are links, with
 * a switch in Settings, Appearance. The core finds the addresses; here the
 * stub bridge answers as the core does under the setting, which the shells'
 * bridges read from the same preference. Every host is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

const ID = "0123456789abcdef";
const AGENDA = "https://docs.example.test/shared/q4-vendor-review";

async function mail(page: Page, kind: "text" | "html") {
  await page.addInitScript(
    ({ id, agenda, kind }) => {
      const on = () => localStorage.getItem("textLinks") !== "false";
      const parts = [
        { text: "Hi Minh,\n\nThe agenda and slides for the Q4 vendor review are here:\n" },
        { text: agenda, href: agenda },
        { text: "\n\nYou can also find them on " },
        { text: "www.example.test/reviews", href: "https://www.example.test/reviews" },
        { text: ".\nThe old copy: " },
        { text: "http://192.0.2.7/slides", href: `https://nomailer-link.invalid/${id}` },
        { text: "\nQuestions? Write to " },
        { text: "lan.nguyen@example.test", href: "mailto:lan.nguyen@example.test" },
        { text: ".\n\nLan <b>not markup</b>\n" },
      ];
      const link = (href: string, url: string, host: string, registrable?: string) => ({ href, url, host, asciiHost: host, registrable, reasons: [] as string[] });
      const links = [
        link(agenda, agenda, "docs.example.test", "example.test"),
        link("https://www.example.test/reviews", "https://www.example.test/reviews", "www.example.test", "example.test"),
        { ...link(`https://nomailer-link.invalid/${id}`, "http://192.0.2.7/slides", "192.0.2.7"), reasons: ["numeric"] },
      ];
      const html = () =>
        "<!doctype html><html><head><meta charset='utf-8'></head><body style='margin:0;font:16px sans-serif'><p>" +
        (on() ? `<a href="${agenda}" data-nomailer-address="">${agenda}</a>` : agenda) +
        "</p></body></html>";
      const message = () => ({
        subject: "Q4 vendor review: agenda and slides",
        from: [{ name: "Lan Nguyen", email: "lan.nguyen@example.test" }],
        to: [{ name: "Minh Tran", email: "pilot@example.test" }],
        cc: [],
        date: 1_700_000_000,
        text: parts.map((p) => p.text).join(""),
        ...(kind === "text" && on() ? { textSegments: parts } : {}),
        html: kind === "html" ? html() : null,
        blockedRemote: 0,
        remotePolicy: "ask",
        attachments: [],
        links: on() ? links : [],
      });
      (window as unknown as { __nomailerStubOverrides: Record<string, unknown> }).__nomailerStubOverrides = {
        loadMessage: message,
        renderEml: message,
        openEmlFile: () => ({ token: "eml-1", name: "agenda.eml", size: 100, message: message() }),
      };
    },
    { id: ID, agenda: AGENDA, kind },
  );
}

const followed = (page: Page) =>
  page.evaluate(() => window.__nomailerStub!.calls.filter((c) => c.method === "followFrameLink").map((c) => c.args[0]));

/** The setting changes in the Settings window; this window hears of it. */
async function setting(page: Page, on: boolean) {
  await page.evaluate((v) => {
    localStorage.setItem("textLinks", String(v));
    window.__nomailerStub!.emit("onSettingsChanged", "appearance");
  }, on);
}

async function openFirst(page: Page) {
  await page.goto("/");
  await page.locator("button.row").first().click();
}

test("addresses of a text message open like links, with the chip and the warning", async ({ page }) => {
  await mail(page, "text");
  await openFirst(page);
  const body = page.locator("article.reader pre.body");
  await expect(body.getByRole("link")).toHaveCount(4);
  await expect(body).toContainText("Lan <b>not markup</b>");
  const chip = page.locator("[data-link-chip]");
  await body.getByText(AGENDA).hover();
  await expect(chip).toHaveText(AGENDA);
  await expect(chip.locator("b")).toHaveText("example.test");
  await body.getByText("http://192.0.2.7/slides").hover();
  await expect(chip).toContainText("Check before opening");
  await body.getByText("lan.nguyen@example.test").hover();
  await expect(chip).toHaveText("Email lan.nguyen@example.test");
  await page.mouse.move(5, 5);
  await expect(chip).toHaveCount(0);

  await body.getByText(AGENDA).click();
  await body.getByText("www.example.test/reviews").focus();
  await expect(chip).toHaveText("https://www.example.test/reviews");
  await page.keyboard.press("Enter");
  await body.getByText("lan.nguyen@example.test").click();
  await body.getByText("http://192.0.2.7/slides").click();
  expect(await followed(page)).toEqual([
    AGENDA,
    "https://www.example.test/reviews",
    "mailto:lan.nguyen@example.test",
    `https://nomailer-link.invalid/${ID}`,
  ]);
  // The window itself went nowhere; the shell answers the last one with the link's id.
  await expect(body).toBeVisible();
  await page.evaluate((i) => window.__nomailerStub!.emit("onMailLink", i), ID);
  await expect(page.getByRole("alertdialog", { name: "This link looks suspicious" })).toContainText("numeric address");
  expect(await calls(page)).not.toContain("openMailLink");
});

test("selecting across a link opens nothing, and the copy holds the text without a link", async ({ page }) => {
  await mail(page, "text");
  await openFirst(page);
  const link = page.locator("article.reader pre.body").getByText(AGENDA);
  const box = (await link.boundingBox())!;
  const y = box.y + box.height / 2;
  // A drag that starts and ends inside the link selects its text.
  await page.mouse.move(box.x + 10, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width - 10, y, { steps: 8 });
  await page.mouse.up();
  const selected = await page.evaluate(() => String(window.getSelection()));
  expect(selected.length).toBeGreaterThan(10);
  expect(AGENDA).toContain(selected);
  expect(await followed(page)).toEqual([]);

  const copied = await page.evaluate(() => {
    const pre = document.querySelector("article.reader pre.body")!;
    window.getSelection()!.selectAllChildren(pre);
    const data = new DataTransfer();
    pre.dispatchEvent(new ClipboardEvent("copy", { clipboardData: data, bubbles: true, cancelable: true }));
    return { text: data.getData("text/plain"), html: data.getData("text/html"), shown: pre.textContent };
  });
  expect(copied.text.trim()).toBe(copied.shown!.trim());
  expect(copied.html).toContain(AGENDA);
  expect(copied.html).toContain("&lt;b&gt;not markup&lt;/b&gt;");
  expect(copied.html).not.toMatch(/<a[\s>]|href|role=|nomailer-link/);
});

test("the setting changes the open message at once, text and HTML", async ({ page }) => {
  await mail(page, "text");
  await openFirst(page);
  const body = page.locator("article.reader pre.body");
  await expect(body.getByRole("link")).toHaveCount(4);
  const text = await body.textContent();
  await body.getByText(AGENDA).hover();
  await setting(page, false);
  await expect(body.getByRole("link")).toHaveCount(0);
  await expect(page.locator("[data-link-chip]")).toHaveCount(0);
  expect(await body.textContent()).toBe(text);
  await setting(page, true);
  await expect(body.getByRole("link")).toHaveCount(4);
});

test("an HTML message shows and drops its links with the setting", async ({ page }) => {
  await mail(page, "html");
  await openFirst(page);
  const link = page.frameLocator("article.reader iframe.body").locator("a");
  await expect(link).toHaveText(AGENDA);
  await setting(page, false);
  await expect(link).toHaveCount(0);
  await expect(page.frameLocator("article.reader iframe.body").locator("p")).toHaveText(AGENDA);
  await setting(page, true);
  await expect(link).toHaveText(AGENDA);
});

test("the conversation, the message window and an opened file have the links too", async ({ page }) => {
  await mail(page, "text");
  await page.addInitScript(() => {
    window.__nomailerStubConversation = { size: 2, unread: [] };
  });
  await openFirst(page);
  const thread = page.locator(".thread pre.body").last();
  await thread.getByText(AGENDA).hover();
  await expect(page.locator("[data-link-chip]")).toHaveText(AGENDA);
  await setting(page, false);
  await expect(page.locator(".thread pre.body").getByRole("link")).toHaveCount(0);
  await setting(page, true);

  await page.keyboard.press("ControlOrMeta+o");
  const viewer = page.getByRole("dialog", { name: "Message file agenda.eml" });
  await expect(viewer.locator("pre.body").getByRole("link")).toHaveCount(4);
  await setting(page, false);
  await expect(viewer.locator("pre.body").getByRole("link")).toHaveCount(0);

  await page.evaluate(() => localStorage.removeItem("textLinks"));
  await page.goto("/?window=message&email=12");
  await page.locator("pre.body").getByText(AGENDA).click();
  expect(await followed(page)).toEqual([AGENDA]);
  await setting(page, false);
  await expect(page.locator("pre.body").getByRole("link")).toHaveCount(0);
});

test("the switch is the last row of Layout, on by default, and found by search", async ({ page }) => {
  await page.goto("/?window=settings");
  for (const word of ["url", "link", "address"]) {
    await page.getByPlaceholder("Search settings").fill(word);
    await expect(page.getByRole("button", { name: /Turn addresses into links/ })).toBeVisible();
  }
  await page.getByRole("button", { name: /Turn addresses into links/ }).click();
  const toggle = page.getByRole("switch", { name: "Turn addresses into links" });
  await expect(toggle).toBeChecked();
  const rows = page.locator("section", { has: toggle }).locator(".row");
  await expect(rows.last()).toContainText("Web and email addresses written as plain text in a message open with a click.");
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  expect(await page.evaluate(() => localStorage.getItem("textLinks"))).toBe("false");
  const sent = await page.evaluate(() => window.__nomailerStub!.calls.filter((c) => c.method === "settingsChanged").map((c) => c.args[0]));
  expect(sent).toEqual(["appearance"]);
});
