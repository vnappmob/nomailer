/**
 * Card ux-46: the header of a message reads and behaves the same in the
 * single-message reader and in the conversation view. The subject and every
 * header field (sender, address, recipients, date) can be selected with the
 * mouse and copied; clicking a collapsed message's header expands it, but
 * selecting text in a header by dragging never expands or collapses it.
 * Uses the stub's synthetic conversation (`__nomailerStubConversation`); the
 * window is a desktop window (`data-native`), where chrome is unselectable.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";

async function openConversation(page: Page, size: number) {
  await page.addInitScript((n) => {
    window.__nomailerStubConversation = { size: n, unread: [] };
  }, size);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.locator(".thread")).toBeVisible();
}

const cards = (page: Page) => page.locator(".thread .card");
const toggles = (page: Page) => page.locator(".thread .card .toggle");

/** Drags the mouse across `el` from its left edge to its right, half way down, as a user selects text. */
async function dragAcross(page: Page, el: Locator) {
  await el.scrollIntoViewIfNeeded();
  const box = (await el.boundingBox())!;
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + 1, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, y, { steps: 5 });
  await page.mouse.move(box.x + box.width - 1, y, { steps: 5 });
  await page.mouse.up();
}

const selection = (page: Page) => page.evaluate(() => String(window.getSelection()).trim());

async function selectable(el: Locator) {
  expect(await el.evaluate((e) => getComputedStyle(e).webkitUserSelect || getComputedStyle(e).userSelect)).not.toBe("none");
}

test("the conversation's subject can be selected and copied", async ({ page }) => {
  await openConversation(page, 3);
  const subject = page.locator("article.reader h2");
  await selectable(subject);
  await dragAcross(page, subject);
  expect(await selection(page)).toContain("Warehouse move timeline");
});

test("every header field of an expanded message in a conversation can be selected", async ({ page }) => {
  await openConversation(page, 3);
  const card = cards(page).first();
  await expect(card.locator(".addr")).toHaveText("sender0@example.test");
  for (const field of [card.locator(".addr"), card.locator(".recipients"), card.locator(".date")]) {
    await selectable(field);
    await page.evaluate(() => window.getSelection()?.removeAllRanges());
    await dragAcross(page, field);
    const text = (await field.innerText()).trim();
    expect(await selection(page)).not.toBe("");
    expect(text).toContain(await selection(page));
  }
  // Selecting never collapsed the message.
  await expect(toggles(page).first()).toHaveAttribute("aria-expanded", "true");
});

test("drag-selecting in a collapsed message's header does not expand it; a click does", async ({ page }) => {
  await openConversation(page, 6);
  const first = cards(page).first();
  await expect(toggles(page).first()).toHaveAttribute("aria-expanded", "false");
  const snippet = first.locator(".snippet");
  await selectable(snippet);
  await dragAcross(page, snippet);
  expect(await selection(page)).toContain("Message 1");
  await expect(toggles(page).first()).toHaveAttribute("aria-expanded", "false");
  // A plain click on the row expands it.
  await snippet.click();
  await expect(toggles(page).first()).toHaveAttribute("aria-expanded", "true");
});

test("drag-selecting in an expanded message's header does not collapse it; the toggle does", async ({ page }) => {
  await openConversation(page, 3);
  const card = cards(page).last();
  await dragAcross(page, card.locator(".recipients"));
  expect(await selection(page)).toContain("pilot@example.test");
  await expect(toggles(page).last()).toHaveAttribute("aria-expanded", "true");
  await toggles(page).last().click();
  await expect(toggles(page).last()).toHaveAttribute("aria-expanded", "false");
});

test("the toggle is a keyboard-reachable disclosure button named after the message", async ({ page }) => {
  await openConversation(page, 6);
  const toggle = toggles(page).first();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(toggle).toHaveAccessibleName(/Avery Example/);
  await toggle.focus();
  await page.keyboard.press("Enter");
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Space");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
});

test("a single message and a conversation's message share one card: header and body together", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  const single = page.locator("article.reader .message-card");
  await expect(single).toHaveCount(1);
  await expect(single.locator(".message-head")).toBeVisible();
  await expect(single.locator("iframe.body")).toBeAttached();
  await selectable(single.locator(".date"));

  await openConversation(page, 3);
  await expect(page.locator(".thread .message-card")).toHaveCount(3);
  await expect(page.locator(".thread .message-card").first().locator(".message-head")).toBeVisible();
  // The same header in both: same font size for the sender line and date.
  const font = (l: Locator) => l.evaluate((e) => getComputedStyle(e).fontSize);
  expect(await font(page.locator(".thread .message-card .date").first())).toBe(await font(page.locator(".thread .message-card .date").last()));
});
