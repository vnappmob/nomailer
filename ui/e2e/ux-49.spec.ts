/**
 * Card ux-49: the message list after a delete, the arrow keys, and a click on
 * a new-mail notification ("Moving through the list" and "After a message
 * leaves the list" in docs/06-design-system.md; "Notifications" in
 * docs/02-architecture.md). The Inbox is a list of eight synthetic messages
 * that the stub's delete and move change, so the list behaves as the store does.
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

type Recorded = { method: string; args: unknown[] };

const ROWS = "button.row";
const ids = [101, 102, 103, 104, 105, 106, 107, 108];

/** A stateful Inbox (folder 1): delete and move take rows out, a move back puts them in again. */
async function statefulInbox(page: Page) {
  await page.addInitScript((list) => {
    const now = Math.floor(Date.now() / 1000);
    const all = list.map((id, i) => ({
      id,
      subject: `Message ${id}`,
      from: [{ name: `Sender ${i}`, email: `sender${i}@example.test` }],
      receivedAt: now - (i + 1) * 600,
      unread: false,
      flagged: false,
      preview: `Preview ${id}`,
    }));
    let shown = [...all];
    const rows = (box: unknown, offset: unknown) => (Number(box) === 1 && Number(offset) === 0 ? shown : []);
    const out = (id: unknown) => (shown = shown.filter((r) => r.id !== Number(id)));
    const back = (id: unknown, to: unknown) => {
      const row = all.find((r) => r.id === Number(id));
      if (Number(to) === 1 && row && !shown.includes(row)) shown = all.filter((r) => shown.includes(r) || r === row);
      else if (Number(to) !== 1) out(id);
    };
    window.__nomailerStubOverrides = {
      listEmails: rows,
      listConversations: (box: unknown, offset: unknown) => rows(box, offset).map((r) => ({ ...r, count: 1, unreadCount: 0 })),
      deleteEmail: (id: unknown) => out(id),
      deleteConversation: (id: unknown) => out(id),
      moveEmail: (id: unknown, _from: unknown, to: unknown) => back(id, to),
      moveConversation: (id: unknown, _from: unknown, to: unknown) => back(id, to),
    };
  }, ids);
}

const loaded = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "loadMessage").map((c) => Number(c.args[0])),
  );
const active = (page: Page) => page.locator(`${ROWS}.active`);

async function openInbox(page: Page) {
  await statefulInbox(page);
  await page.goto("/");
  await expect(page.locator(ROWS)).toHaveCount(ids.length);
}

test.describe("ux-49: after a message leaves the list", () => {
  test("Delete opens the row below, the one above for the last row, and Undo puts it back", async ({ page }) => {
    await openInbox(page);
    await page.locator("#row-103").click();
    await page.keyboard.press("Delete");
    await expect(page.locator("#row-103")).toHaveCount(0);
    await expect(active(page)).toHaveAttribute("id", "row-104");
    await expect.poll(async () => (await loaded(page)).at(-1)).toBe(104);
    // The focus followed into the list, so the next key acts on the new row.
    await expect(page.locator("#row-104")).toBeFocused();

    // Undo brings the message back; the open row stays.
    await page.keyboard.press("Meta+z");
    await expect(page.locator("#row-103")).toBeVisible();
    await expect(active(page)).toHaveAttribute("id", "row-104");

    // The last row: the one above opens.
    await page.locator("#row-108").click();
    await page.keyboard.press("Delete");
    await expect(page.locator("#row-108")).toHaveCount(0);
    await expect(active(page)).toHaveAttribute("id", "row-107");
  });

  test("the command bar's Delete and Archive open the next row too", async ({ page }) => {
    await openInbox(page);
    await page.locator("#row-102").click();
    await page.getByRole("button", { name: "Delete", exact: true }).first().click();
    await expect(page.locator("#row-102")).toHaveCount(0);
    await expect(active(page)).toHaveAttribute("id", "row-103");
    await page.getByRole("button", { name: "Archive", exact: true }).first().click();
    await expect(page.locator("#row-103")).toHaveCount(0);
    await expect(active(page)).toHaveAttribute("id", "row-104");
  });

  test("a multiple selection deleted opens the row after the last removed one", async ({ page }) => {
    await openInbox(page);
    await page.locator("#row-102").click();
    await page.locator("#row-104").click({ modifiers: ["Shift"] });
    await expect(page.getByText("3 selected")).toBeVisible();
    await page.keyboard.press("Delete");
    await expect(page.locator(ROWS)).toHaveCount(ids.length - 3);
    await expect(active(page)).toHaveAttribute("id", "row-105");
    await expect.poll(async () => (await loaded(page)).at(-1)).toBe(105);
  });
});

test.describe("ux-49: arrow keys", () => {
  test("the highlight follows every key at once; the body opens once the keys rest", async ({ page }) => {
    await openInbox(page);
    await page.locator("#row-101").click();
    await expect.poll(async () => (await loaded(page)).at(-1)).toBe(101);
    const before = (await loaded(page)).length;

    // Five presses inside the rest time, as a held key repeats.
    const seen = await page.evaluate(async () => {
      const out: (string | undefined)[] = [];
      for (let i = 0; i < 5; i++) {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, repeat: i > 0 }));
        // The highlight is there before the next frame.
        await Promise.resolve();
        await new Promise((r) => requestAnimationFrame(() => r(null)));
        out.push(document.querySelector("button.row.active")?.id);
      }
      return out;
    });
    expect(seen).toEqual(["row-102", "row-103", "row-104", "row-105", "row-106"]);
    // Only the row the keys stopped on was opened.
    await expect.poll(async () => (await loaded(page)).slice(before)).toEqual([106]);
    await page.waitForTimeout(300);
    expect((await loaded(page)).slice(before)).toEqual([106]);
  });

  test("a row under the resting pointer loses its hover look while the keys move; a real move brings it back", async ({ page }) => {
    await openInbox(page);
    await page.locator("#row-101").click();
    const hovered = page.locator("#row-104");
    const box = await hovered.boundingBox();
    if (!box) throw new Error("row 104 not laid out");
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    const quick = page.locator("li").filter({ has: hovered }).locator(".quick");
    await expect(quick).toBeVisible();
    const bg = () => hovered.evaluate((el) => getComputedStyle(el).backgroundColor);
    // The hover background may fade in.
    await expect.poll(bg).not.toBe("rgba(0, 0, 0, 0)");
    await page.waitForTimeout(250);
    const hoverBg = await bg();

    await page.keyboard.press("ArrowDown");
    await expect(active(page)).toHaveAttribute("id", "row-102");
    await expect(quick).toBeHidden();
    const restBg = await page.locator("#row-105").evaluate((el) => getComputedStyle(el).backgroundColor);
    await expect.poll(() => hovered.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(restBg);
    expect(restBg).not.toBe(hoverBg);

    // A move event at the same place (content scrolled under the pointer) changes nothing.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await expect(quick).toBeHidden();

    await page.mouse.move(box.x + box.width / 2 + 4, box.y + box.height / 2);
    await expect(quick).toBeVisible();
    await expect.poll(() => hovered.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(hoverBg);
  });

  test("Up and Down keep the row in view in a long list", async ({ page }) => {
    await openInbox(page);
    await page.setViewportSize({ width: 1280, height: 360 });
    await page.locator("#row-101").click();
    for (let i = 0; i < 7; i++) await page.keyboard.press("ArrowDown");
    await expect(active(page)).toHaveAttribute("id", "row-108");
    await expect(page.locator("#row-108")).toBeInViewport();
    for (let i = 0; i < 7; i++) await page.keyboard.press("ArrowUp");
    await expect(active(page)).toHaveAttribute("id", "row-101");
    await expect(page.locator("#row-101")).toBeInViewport();
  });
});

test.describe("ux-49: a click on a new-mail notification", () => {
  test("opens the folder and the message, from another folder", async ({ page }) => {
    await openInbox(page);
    await page.locator("[data-folder='3']").first().click();
    await expect(page.locator(ROWS)).not.toHaveCount(ids.length);
    await page.evaluate(() => window.__nomailerStub?.emit("onOpenMessage", { accountId: 1, mailboxId: 1, emailId: 105 }));
    await expect(page.locator(ROWS)).toHaveCount(ids.length);
    await expect(active(page)).toHaveAttribute("id", "row-105");
    await expect.poll(async () => (await loaded(page)).at(-1)).toBe(105);
  });

  test("the summary notification opens the folder with nothing selected", async ({ page }) => {
    await openInbox(page);
    await page.locator("[data-folder='3']").first().click();
    await page.evaluate(() => window.__nomailerStub?.emit("onOpenMessage", { accountId: 1, mailboxId: 1, emailId: null }));
    await expect(page.locator(ROWS)).toHaveCount(ids.length);
    await expect(active(page)).toHaveCount(0);
  });
});
