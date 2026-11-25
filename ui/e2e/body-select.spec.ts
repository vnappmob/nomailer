/**
 * The text of a message can be selected with the mouse and copied, in the
 * reading pane, the conversation view and the message window. A message
 * with no HTML part (a delivery report, plain text) is shown as text in the
 * page, where the desktop window makes the chrome unselectable
 * (`user-select: none` on the body); an HTML message is shown in a frame.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { lastPrevented, watchDefaults } from "./helpers";

const REPORT_TEXT = "Your message could not be delivered to nobody@example.test.";

/** Every message has no HTML part, as a delivery report from a server. */
async function textOnly(page: Page) {
  await page.addInitScript(() => {
    const plain = (id: number) => ({
      subject: "Failed to deliver message",
      from: [{ name: "Mail Delivery", email: "postmaster@example.test" }],
      to: [{ name: null, email: "pilot@example.test" }],
      cc: [],
      date: 1_700_000_000,
      text: `Your message could not be delivered to nobody@example.test.\n\nMessage ${id}.`,
      html: null,
      blockedRemote: 0,
      remotePolicy: "block",
      attachments: [],
    });
    (window as unknown as { __nomailerStubOverrides: Record<string, unknown> }).__nomailerStubOverrides = {
      loadMessage: (id: unknown) => plain(Number(id)),
    };
  });
}

/** Drags the mouse across the first line of `el`, as a user selects text. */
async function dragAcross(page: Page, el: Locator) {
  const box = (await el.boundingBox())!;
  const y = box.y + 22;
  await page.mouse.move(box.x + 26, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, y, { steps: 5 });
  await page.mouse.move(box.x + box.width - 10, y, { steps: 5 });
  await page.mouse.up();
}

/** Selects text of a text-only body with the mouse; Cmd/Ctrl+C copies it and the context menu stays the platform's. */
async function selectsAndCopies(page: Page, body: Locator) {
  await expect(body).toContainText("could not be delivered");
  expect(await body.evaluate((e) => getComputedStyle(e).webkitUserSelect || getComputedStyle(e).userSelect)).not.toBe("none");
  await dragAcross(page, body);
  const selected = await page.evaluate(() => String(window.getSelection()));
  expect(REPORT_TEXT).toContain(selected.trim());
  expect(selected.trim().length).toBeGreaterThan(10);
  // Copy: the event reaches the document with the selection, and nothing cancels it.
  await page.evaluate(() => {
    const w = window as unknown as { __copied?: { text: string; prevented: boolean } };
    document.addEventListener(
      "copy",
      (e) => setTimeout(() => (w.__copied = { text: String(window.getSelection()), prevented: e.defaultPrevented }), 0),
      { once: true },
    );
  });
  await page.keyboard.press("ControlOrMeta+c");
  await expect.poll(() => page.evaluate(() => (window as unknown as { __copied?: unknown }).__copied)).toEqual({
    text: selected,
    prevented: false,
  });
  const box = (await body.boundingBox())!;
  await page.mouse.click(box.x + box.width / 3, box.y + 22, { button: "right" });
  expect(await lastPrevented(page, "contextmenu")).toBe(false);
}

test("a delivery report in the reading pane can be selected and copied", async ({ page }) => {
  await watchDefaults(page);
  await textOnly(page);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await selectsAndCopies(page, page.locator("article.reader pre.body"));
});

test("a text-only message in the conversation view can be selected and copied", async ({ page }) => {
  await watchDefaults(page);
  await textOnly(page);
  await page.addInitScript(() => {
    window.__nomailerStubConversation = { size: 2, unread: [] };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  await selectsAndCopies(page, page.locator(".thread pre.body").last());
});

test("a text-only message in a window of its own can be selected and copied", async ({ page }) => {
  await watchDefaults(page);
  await textOnly(page);
  await page.goto("/?window=message&email=12");
  await selectsAndCopies(page, page.locator("pre.body"));
});

test("an HTML message in its frame can be selected with the mouse and copied", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  const frame = page.locator("article.reader iframe.body");
  const doc = page.frameLocator("article.reader iframe.body");
  await expect(doc.locator("p").first()).toContainText("agenda");
  const p = (await doc.locator("p").first().boundingBox())!;
  await page.mouse.move(p.x + 2, p.y + p.height / 2);
  await page.mouse.down();
  await page.mouse.move(p.x + p.width - 2, p.y + p.height / 2, { steps: 10 });
  await page.mouse.up();
  const inner = (await frame.elementHandle())!;
  const content = (await inner.contentFrame())!;
  const selected = await content.evaluate(() => String(document.getSelection()));
  expect(selected).toContain("agenda");
  // The frame runs no script (sandbox without `allow-scripts`), so nothing
  // there can cancel Cmd/Ctrl+C, and no listener of a test can observe it
  // either: WebKit runs no event listener in such a document. The copy key
  // reaches the frame when it holds the focus, and the parent page does not
  // see the key at all.
  await page.evaluate(() => {
    const w = window as unknown as { __parentKeys: string[] };
    w.__parentKeys = [];
    window.addEventListener("keydown", (e) => w.__parentKeys.push(e.key), true);
  });
  expect(await content.evaluate(() => document.hasFocus())).toBe(true);
  await page.keyboard.press("ControlOrMeta+c");
  expect(await page.evaluate(() => (window as unknown as { __parentKeys: string[] }).__parentKeys)).toEqual([]);
  expect(await content.evaluate(() => String(document.getSelection()))).toBe(selected);
});
