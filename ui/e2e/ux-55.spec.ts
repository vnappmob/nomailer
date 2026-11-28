/**
 * Card ux-55: the frame of the selected row is not cut by the hairlines
 * between rows; the selection pane shows the stack above the shown message;
 * a message whose body is not stored yet keeps a steady card, with a loading
 * indicator that shows only after a short delay ("Message list", "Selection
 * pane" and "Loading a message body" in docs/06-design-system.md).
 */
import { expect, test, type Page } from "@playwright/test";

async function setUp(page: Page, options: { delay?: number; fail?: boolean } = {}) {
  await page.addInitScript((o) => {
    const now = Math.floor(Date.now() / 1000);
    const rows = Array.from({ length: 5 }, (_, i) => ({
      id: 100 + i,
      subject: `Synthetic subject ${i}`,
      from: [{ name: `Sender ${i}`, email: `sender${i}@example.test` }],
      receivedAt: now - i * 3600,
      unread: false,
      flagged: false,
      preview: `Preview ${i}`,
    }));
    const list = (box: unknown, offset: unknown) => (Number(box) === 1 && Number(offset) === 0 ? rows : []);
    window.__nomailerStubOverrides = {
      listConversations: list,
      listEmails: list,
      listConversation: (id: unknown) => rows.filter((r) => r.id === Number(id)),
      loadMessage: async (id: unknown) => {
        const r = rows.find((x) => x.id === Number(id)) ?? rows[0]!;
        await new Promise((resolve) => setTimeout(resolve, o.delay ?? 0));
        if (o.fail) throw new Error("The server did not answer.");
        return {
          subject: r.subject,
          from: r.from,
          to: [{ name: "Pilot", email: "pilot@example.test" }],
          cc: [],
          date: r.receivedAt,
          text: `Body of message ${r.id}`,
          html: `<!doctype html><html><body><p>Body of message ${r.id}</p></body></html>`,
          blockedRemote: 0,
          remotePolicy: "ask",
          attachments: [],
        };
      },
    };
  }, options);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

for (const scheme of ["light", "dark"] as const) {
  test(`the frame of the focused row is drawn over the hairlines (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await setUp(page);
    const rows = page.locator("button.row");
    await rows.nth(2).click();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowUp");
    const row = rows.nth(2);
    await expect(row).toBeFocused();
    const frame = () =>
      row.evaluate((el) => {
        const after = getComputedStyle(el, "::after");
        const before = getComputedStyle(el, "::before");
        return {
          outline: getComputedStyle(el).outlineStyle,
          position: after.position,
          width: after.width,
          rowWidth: getComputedStyle(el).width,
          height: after.height,
          rowHeight: getComputedStyle(el).height,
          border: after.borderTopWidth + after.borderRightWidth + after.borderBottomWidth + after.borderLeftWidth,
          color: after.borderTopColor,
          zAfter: after.zIndex,
          zBefore: before.zIndex,
          content: after.content,
        };
      });
    // Colours settle with the theme transition; poll until they do.
    await expect.poll(async () => (await frame()).color).not.toBe("rgba(0, 0, 0, 0)");
    const f = await frame();
    expect(f.outline).toBe("none");
    expect(f.position).toBe("absolute");
    expect(f.border).toBe("2px2px2px2px");
    expect(f.width).toBe(f.rowWidth);
    expect(f.height).toBe(f.rowHeight);
    expect(f.zAfter).toBe("1");
    expect(f.zBefore).toBe("auto");
  });
}

test("the stack is above the shown message in the selection pane", async ({ page }) => {
  await setUp(page);
  const rows = page.locator("button.row");
  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ["ControlOrMeta"] });
  await rows.nth(3).click({ modifiers: ["ControlOrMeta"] });
  const pane = page.locator(".summary");
  const shown = pane.getByRole("region", { name: "Selected message: Synthetic subject 3" });
  await expect(shown).toBeVisible();
  const stack = pane.getByRole("list", { name: "Other selected messages" });
  const buttons = stack.getByRole("button");
  await expect(buttons).toHaveCount(2);
  const s = (await stack.boundingBox())!;
  const m = (await shown.boundingBox())!;
  expect(s.y + s.height).toBeLessThanOrEqual(m.y + 12);
  expect(s.y).toBeLessThan(m.y);
  // The card next to the message is the first in list order, the further one is higher.
  const near = (await buttons.nth(0).boundingBox())!;
  const far = (await buttons.nth(1).boundingBox())!;
  expect(far.y).toBeLessThan(near.y);
  // The count and the actions stay on top of everything.
  const bar = (await pane.locator(".bar").boundingBox())!;
  expect(bar.y + bar.height).toBeLessThanOrEqual(s.y);
});

test("a body that is slow to load shows a steady card, and the indicator only after a delay", async ({ page }) => {
  await setUp(page, { delay: 1200 });
  await page.locator("button.row").nth(1).click();
  const card = page.getByRole("region", { name: "Message", exact: true });
  await expect(card).toBeVisible();
  const loading = page.getByTestId("body-loading");
  await expect(loading).toBeVisible();
  // Fast loads never flash it: nothing is said before the delay.
  await expect(loading.getByText("Loading message…")).toHaveCount(0);
  await expect(loading.getByText("Loading message…")).toBeVisible({ timeout: 900 });
  const pane = (await page.locator("article.reader").boundingBox())!;
  const before = (await card.boundingBox())!;
  // The card reaches the bottom of the pane from the start.
  expect(before.y + before.height).toBeGreaterThanOrEqual(pane.y + pane.height - 40);
  await expect(card.frameLocator("iframe.body").getByText("Body of message 101")).toBeVisible();
  await expect(page.getByTestId("body-loading")).toHaveCount(0);
  await expect.poll(async () => Math.round((await card.boundingBox())!.height)).toBe(Math.round(before.height));
});

test("a fast load shows no loading indicator", async ({ page }) => {
  await setUp(page, { delay: 20 });
  await page.locator("button.row").nth(1).click();
  const card = page.getByRole("region", { name: "Message", exact: true });
  await expect(card.frameLocator("iframe.body").getByText("Body of message 101")).toBeVisible();
  await expect(page.getByText("Loading message…")).toHaveCount(0);
});

test("a failed load still shows the error", async ({ page }) => {
  await setUp(page, { fail: true });
  await page.locator("button.row").nth(1).click();
  await expect(page.getByRole("alert").filter({ hasText: "The server did not answer." })).toBeVisible();
  await expect(page.getByTestId("body-loading")).toHaveCount(0);
});
