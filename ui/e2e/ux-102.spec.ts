/**
 * Card ux-102: a link clicked in a message frame is cancelled in the frame
 * and handed to the shell, so the frame keeps the message. Only Chromium
 * runs the listeners the page adds to a sandboxed frame (in WebKit the shell
 * is asked about the navigation instead), so these run with
 * `NOMAILER_E2E_BROWSER=chrome`. Every host is synthetic.
 */
import { expect, test } from "@playwright/test";
import { calls } from "./helpers";

test("a clicked link goes to the shell and the message stays", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "WebKit does not run the listeners");
  await page.addInitScript(() => {
    const html =
      "<!doctype html><html><body><p id='marker'>Synthetic message</p>" +
      "<p><a href='https://docs.example.test/slides'>slides</a></p></body></html>";
    (window as unknown as { __nomailerStubOverrides: Record<string, unknown> }).__nomailerStubOverrides = {
      loadMessage: () => ({
        subject: "Links",
        from: [{ name: "News", email: "news@example.test" }],
        to: [{ name: null, email: "pilot@example.test" }],
        cc: [],
        date: 1_700_000_000,
        text: "",
        html,
        blockedRemote: 0,
        remotePolicy: "ask",
        attachments: [],
        links: [],
      }),
    };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  const frame = page.frameLocator("article.reader iframe.body");
  const link = frame.getByText("slides");
  await link.click();
  await link.click({ modifiers: ["Shift"] });
  await link.click({ button: "middle" });
  await link.press("Enter");
  await expect.poll(async () => (await calls(page)).filter((m) => m === "followFrameLink").length).toBe(4);
  await expect(frame.locator("#marker")).toBeVisible();
});
