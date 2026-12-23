/**
 * Card ux-108: the hover highlight of message rows never sticks. Only the row
 * under the pointer shows it, and none does after a drag onto a folder, after
 * a cancelled drag away from the list, or while rows are dragged; it follows
 * the rows when the list scrolls under a resting pointer.
 *
 * What is checked is what is painted: the rows whose background is the hover
 * colour, and the quick-action bars shown.
 */
import { expect, test, type Page } from "@playwright/test";

/** Ids of the rows painted with the hover background, and how many quick-action bars show. */
async function painted(page: Page): Promise<{ rows: string[]; quick: number }> {
  return page.evaluate(() => {
    const list = document.querySelector(".viewport")!;
    const probe = document.createElement("div");
    probe.style.background = "var(--surface-hover)";
    list.append(probe);
    const hover = getComputedStyle(probe).backgroundColor;
    probe.remove();
    const rows = Array.from(document.querySelectorAll<HTMLElement>("button.row"))
      .filter((r) => getComputedStyle(r).backgroundColor === hover)
      .map((r) => r.id);
    const quick = Array.from(document.querySelectorAll<HTMLElement>(".viewport .quick")).filter(
      (q) => getComputedStyle(q).display !== "none",
    ).length;
    return { rows, quick };
  });
}

/** The id of the row at a point of the window, or null. */
function rowAtPoint(page: Page, x: number, y: number): Promise<string | null> {
  return page.evaluate(([px, py]) => document.elementFromPoint(px, py)?.closest("li")?.querySelector("button.row")?.id ?? null, [x, y]);
}

async function centre(page: Page, selector: string) {
  const box = (await page.locator(selector).first().boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

const ROW = (i: number) => `button.row >> nth=${i}`;
const PROJECTS = "button[data-folder='6']";

/** An Inbox of 300 synthetic messages, enough to scroll. */
async function longInbox(page: Page) {
  await page.addInitScript(() => {
    const now = Math.floor(Date.now() / 1000);
    const total = 300;
    const row = (i: number) => ({
      id: 1_000_000 + i,
      subject: `Synthetic subject ${i}`,
      from: [{ name: `Sender ${i % 40}`, email: `sender${i % 40}@example.test` }],
      receivedAt: now - i * 60,
      unread: false,
      flagged: false,
      preview: `Preview of synthetic message ${i}.`,
      count: 1,
      unreadCount: 0,
    });
    // Messages moved or deleted leave the Inbox.
    const gone = new Set<number>();
    const leave = (id: unknown) => void gone.add(Number(id));
    const rows = (box: unknown, offset: unknown, limit: unknown) => {
      if (Number(box) !== 1) return [];
      const all = [];
      for (let i = 0; i < total; i++) if (!gone.has(1_000_000 + i)) all.push(row(i));
      return all.slice(Number(offset), Number(offset) + Number(limit));
    };
    window.__nomailerStubOverrides = {
      listMailboxes: [
        { id: 1, name: "Inbox", role: "inbox", parentId: null, total, unread: 0, listComplete: true },
        { id: 3, name: "Sent", role: "sent", parentId: null, total: 0, unread: 0, listComplete: true },
        { id: 5, name: "Deleted Items", role: "trash", parentId: null, total: 0, unread: 0, listComplete: true },
        { id: 6, name: "Projects", role: null, parentId: null, total: 0, unread: 0, listComplete: true },
      ],
      moveConversation: leave,
      moveEmail: leave,
      deleteConversation: leave,
      deleteEmail: leave,
      listConversations: rows,
      listEmails: rows,
      listConversation: (id: unknown) => [row(Number(id) % 1_000_000)],
    };
  });
}

async function openInbox(page: Page) {
  await longInbox(page);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

test("only the row under the pointer shows hover, with its quick actions", async ({ page }) => {
  await openInbox(page);
  const ids = await page.locator("button.row").evaluateAll((rs) => rs.map((r) => r.id));
  const a = await centre(page, ROW(1));
  await page.mouse.move(a.x, a.y, { steps: 3 });
  await expect.poll(() => painted(page)).toEqual({ rows: [ids[1]], quick: 1 });
  const b = await centre(page, ROW(3));
  await page.mouse.move(b.x, b.y, { steps: 5 });
  await expect.poll(() => painted(page)).toEqual({ rows: [ids[3]], quick: 1 });
  // Over the reading pane, nothing.
  await page.mouse.move(b.x + 900, b.y, { steps: 5 });
  await expect.poll(() => painted(page)).toEqual({ rows: [], quick: 0 });
});

test("no row shows hover while rows are dragged, nor after the drop on a folder", async ({ page }) => {
  await openInbox(page);
  const from = await centre(page, ROW(1));
  await page.mouse.move(from.x, from.y, { steps: 3 });
  await page.mouse.down();
  // Sideways first, so the press becomes a drag to a folder and not a range (card ux-109).
  await page.mouse.move(from.x - 12, from.y + 2, { steps: 3 });
  // Across the other rows, then onto the folder.
  const over = await centre(page, ROW(3));
  await page.mouse.move(over.x, over.y, { steps: 8 });
  await expect(page.locator(".drag-ghost")).toHaveCount(1);
  await expect.poll(() => painted(page)).toEqual({ rows: [], quick: 0 });
  const to = await centre(page, PROJECTS);
  await page.mouse.move(to.x, to.y, { steps: 12 });
  await page.mouse.up();
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
  await expect.poll(() => painted(page)).toEqual({ rows: [], quick: 0 });
});

test("a drag cancelled with Escape over the list leaves hover on the row under the pointer only", async ({ page }) => {
  await openInbox(page);
  const from = await centre(page, ROW(0));
  await page.mouse.move(from.x, from.y, { steps: 3 });
  await page.mouse.down();
  // Sideways first, so the press becomes a drag to a folder and not a range (card ux-109).
  await page.mouse.move(from.x - 12, from.y + 2, { steps: 3 });
  const to = await centre(page, ROW(3));
  await page.mouse.move(to.x, to.y, { steps: 10 });
  await expect(page.locator(".drag-ghost")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
  const under = await rowAtPoint(page, to.x, to.y);
  await expect.poll(() => painted(page)).toEqual({ rows: [under], quick: 1 });
});

test("a drag released outside the list leaves no hover", async ({ page }) => {
  await openInbox(page);
  const from = await centre(page, ROW(2));
  await page.mouse.move(from.x, from.y, { steps: 3 });
  await page.mouse.down();
  const to = await centre(page, "footer.status");
  await page.mouse.move(to.x, to.y, { steps: 12 });
  await page.mouse.up();
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
  await expect.poll(() => painted(page)).toEqual({ rows: [], quick: 0 });
});

test("the hover follows the rows when the list scrolls under a resting pointer", async ({ page }) => {
  await openInbox(page);
  const p = await centre(page, ROW(2));
  await page.mouse.move(p.x, p.y, { steps: 3 });
  const first = await rowAtPoint(page, p.x, p.y);
  await expect.poll(() => painted(page)).toEqual({ rows: [first], quick: 1 });

  // Scrolled by a script (as revealing the selected row does): no pointer event at all.
  await page.locator(".viewport").evaluate((v) => {
    v.scrollTop += 7 * 56 + 13;
  });
  await expect.poll(() => rowAtPoint(page, p.x, p.y)).not.toBe(first);
  const now = await rowAtPoint(page, p.x, p.y);
  await expect.poll(() => painted(page)).toEqual({ rows: [now], quick: 1 });

  // Scrolled with the wheel over the list.
  await page.mouse.wheel(0, 600);
  await expect.poll(() => rowAtPoint(page, p.x, p.y)).not.toBe(now);
  const later = await rowAtPoint(page, p.x, p.y);
  await expect.poll(() => painted(page)).toEqual({ rows: [later], quick: 1 });
});

test("a list key pauses hover until the pointer moves", async ({ page }) => {
  await openInbox(page);
  await page.locator(ROW(0)).click();
  const p = await centre(page, ROW(2));
  await page.mouse.move(p.x, p.y, { steps: 3 });
  const under = await rowAtPoint(page, p.x, p.y);
  await expect.poll(() => painted(page)).toEqual({ rows: [under], quick: 1 });
  await page.keyboard.press("ArrowDown");
  await expect.poll(async () => (await painted(page)).rows).toEqual([]);
  await page.mouse.move(p.x + 4, p.y, { steps: 2 });
  await expect.poll(() => painted(page)).toEqual({ rows: [under], quick: 1 });
});

test("the hover moves to the row that slides under the pointer when the hovered one is deleted", async ({ page }) => {
  await openInbox(page);
  const ids = await page.locator("button.row").evaluateAll((rs) => rs.map((r) => r.id));
  const p = await centre(page, ROW(1));
  await page.mouse.move(p.x, p.y, { steps: 3 });
  await expect.poll(() => painted(page)).toEqual({ rows: [ids[1]], quick: 1 });
  const del = page.locator("li").filter({ has: page.locator(`#${ids[1]}`) }).locator(".quick button[aria-label='Delete']");
  await del.click();
  await expect(page.locator(`#${ids[1]}`)).toHaveCount(0);
  const under = await rowAtPoint(page, p.x, p.y);
  expect(under).toBe(ids[2]);
  await expect.poll(() => painted(page)).toEqual({ rows: [under], quick: 1 });
});

test("the engine's own hover state never paints a row: only the pointer position the list was told", async ({ page }) => {
  // Stands in for the desktop app's WebKit, whose `:hover` stayed on rows the
  // pointer had left: the real mouse rests on one row (the engine hovers it)
  // while the pointer events report another.
  await openInbox(page);
  const ids = await page.locator("button.row").evaluateAll((rs) => rs.map((r) => r.id));
  const a = await centre(page, ROW(1));
  await page.mouse.move(a.x, a.y, { steps: 3 });
  await expect.poll(() => painted(page)).toEqual({ rows: [ids[1]], quick: 1 });
  const b = await centre(page, ROW(4));
  await page.evaluate(([x, y]) => {
    const target = document.elementFromPoint(x, y)!;
    target.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: x, clientY: y, pointerId: 1 }));
  }, [b.x, b.y]);
  await expect.poll(() => painted(page)).toEqual({ rows: [ids[4]], quick: 1 });
});

test("the quick actions of a clicked row go when the pointer leaves it (ux-137)", async ({ page }) => {
  await page.goto("/");
  await page.locator(ROW(1)).click();
  await expect(page.locator(ROW(1))).toBeFocused();
  await expect.poll(async () => (await painted(page)).quick).toBe(1);
  // Over another row only that row shows them; over the reading pane none does.
  const id = await page.locator(ROW(0)).getAttribute("id");
  const other = await centre(page, ROW(0));
  await page.mouse.move(other.x, other.y, { steps: 3 });
  await expect.poll(() => painted(page)).toEqual({ rows: [id], quick: 1 });
  const reader = await centre(page, "article.reader");
  await page.mouse.move(reader.x, reader.y, { steps: 5 });
  await expect.poll(() => painted(page)).toEqual({ rows: [], quick: 0 });
  await expect(page.locator(ROW(1))).toBeFocused();
});
