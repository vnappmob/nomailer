/**
 * Card ux-101: the real destination of a link shows in a chip on hover, and a
 * suspicious link asks before it opens. The core classifies the links and
 * the shell names a clicked suspicious link by its id (`onMailLink`); here
 * the stub bridge stands in for both. Every host is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

const ID = "0123456789abcdef";

async function phishing(page: Page, folderJunk = false) {
  await page.addInitScript(
    ({ id, junk }) => {
      const links = [
        {
          href: `https://nomailer-link.invalid/${id}`,
          url: "https://login.harbor-billing.example.net/session/55120?next=%2Fpay",
          host: "login.harbor-billing.example.net",
          asciiHost: "login.harbor-billing.example.net",
          registrable: "example.net",
          shownHost: "billing.harbor.example.com",
          reasons: junk ? ["mismatch", "junk"] : ["mismatch"],
        },
        {
          href: "https://docs.example.com/shared/slides",
          url: "https://docs.example.com/shared/slides",
          host: "docs.example.com",
          asciiHost: "docs.example.com",
          registrable: "example.com",
          reasons: [],
        },
      ];
      const html =
        "<!doctype html><html><head><meta charset='utf-8'></head><body style='margin:0;font:16px sans-serif'>" +
        `<p><a id="bad" href="https://nomailer-link.invalid/${id}" style="display:inline-block;padding:4px">billing.harbor.example.com</a></p>` +
        `<p><a id="good" href="https://docs.example.com/shared/slides" style="display:inline-block;padding:4px">Q4 vendor review slides</a></p>` +
        "<p style='height:600px'>Thank you</p></body></html>";
      (window as unknown as { __nomailerStubOverrides: Record<string, unknown> }).__nomailerStubOverrides = {
        loadMessage: () => ({
          subject: "Action needed: your invoice is on hold",
          from: [{ name: "Harbor Supplies Billing", email: "billing@harbor-billing.example.net" }],
          to: [{ name: null, email: "pilot@example.test" }],
          cc: [],
          date: 1_700_000_000,
          text: "",
          html,
          blockedRemote: 0,
          remotePolicy: "ask",
          attachments: [],
          links,
        }),
      };
    },
    { id: ID, junk: folderJunk },
  );
}

/** Moves the pointer onto a link of the reading pane's frame. */
async function hoverLink(page: Page, selector: string) {
  const frame = page.frameLocator("article.reader iframe.body");
  const box = (await frame.locator(selector).boundingBox())!;
  await page.mouse.move(box.x + 8, box.y + box.height / 2);
}

function emit(page: Page, id: string) {
  return page.evaluate((i) => window.__nomailerStub!.emit("onMailLink", i), id);
}

test("hovering a link shows its real destination, with a pill for a suspicious one", async ({ page }) => {
  await phishing(page);
  await page.goto("/");
  await page.locator("button.row").first().click();
  const chip = page.locator("[data-link-chip]");
  await hoverLink(page, "#good");
  await expect(chip).toHaveText("https://docs.example.com/shared/slides");
  await expect(chip.locator("b")).toHaveText("example.com");
  await expect(chip).not.toHaveClass(/sus/);
  await hoverLink(page, "#bad");
  await expect(chip).toContainText("https://login.harbor-billing.example.net/session/55120?next=%2Fpay");
  await expect(chip).toContainText("Check before opening");
  await expect(chip).toHaveClass(/sus/);
  await page.mouse.move(5, 5);
  await expect(chip).toHaveCount(0);
});

test("a suspicious link asks, Don't open is the default and nothing opens", async ({ page }) => {
  await phishing(page);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.frameLocator("article.reader iframe.body").locator("#bad")).toBeVisible();
  await emit(page, ID);
  const dialog = page.getByRole("alertdialog", { name: "This link looks suspicious" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("Link text");
  await expect(dialog).toContainText("billing.harbor.example.com");
  await expect(dialog.locator(".row.go b")).toHaveText("example.net");
  await expect(dialog).toContainText("The link text shows billing.harbor.example.com, but the link opens a different site.");
  await expect(dialog).toContainText("If you are not sure, don't open it.");
  await expect(dialog.getByRole("button", { name: "Don't open" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await emit(page, ID);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(await calls(page)).not.toContain("openMailLink");
});

test("Open anyway opens the real address; an id no message lists does nothing", async ({ page }) => {
  await phishing(page, true);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.frameLocator("article.reader iframe.body").locator("#bad")).toBeVisible();
  await emit(page, "ffffffffffffffff");
  await page.waitForTimeout(200);
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await emit(page, ID);
  const dialog = page.getByRole("alertdialog", { name: "This link looks suspicious" });
  await expect(dialog).toContainText("This message is in Junk Email.");
  await dialog.getByRole("button", { name: "Open anyway" }).click();
  await expect(dialog).toHaveCount(0);
  const opened = await page.evaluate(() =>
    window.__nomailerStub!.calls.filter((c) => c.method === "openMailLink").map((c) => c.args[0]),
  );
  expect(opened).toEqual(["https://login.harbor-billing.example.net/session/55120?next=%2Fpay"]);
});
