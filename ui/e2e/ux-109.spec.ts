/**
 * Card ux-109: the look of a multiple selection (option C: a run of selected
 * rows is one block, rounded at its ends, with hairlines in --line-selected
 * inside) and press and drag to select (mostly vertical selects a range,
 * mostly horizontal still drags onto a folder), and Shift+Home, End, Page Up
 * and Page Down.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

/** Five messages today, then the rest three days ago, so a day header lies between rows 4 and 5. */
async function inbox(page: Page) {
  await page.addInitScript(() => {
    const now = Math.floor(Date.now() / 1000);
    const total = 300;
    const row = (i: number) => ({
      id: 1_000_000 + i,
      subject: `Synthetic subject ${i}`,
      from: [{ name: `Sender ${i % 40}`, email: `sender${i % 40}@example.test` }],
      // Today's rows stay today whatever the hour: a few seconds apart.
      receivedAt: i < 5 ? now - i : now - 3 * 86_400 - i * 60,
      unread: false,
      flagged: false,
      preview: `Preview of synthetic message ${i}.`,
      count: 1,
      unreadCount: 0,
    });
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
      listConversations: rows,
      listEmails: rows,
      listConversation: (id: unknown) => [row(Number(id) % 1_000_000)],
    };
  });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const ID = (i: number) => `row-${1_000_000 + i}`;
const ROW = (i: number) => `#${ID(i)}`;

async function centre(page: Page, selector: string) {
  const box = (await page.locator(selector).first().boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** Ids of the rows drawn selected in a multiple selection or a dragged range. */
function selectedRows(page: Page): Promise<string[]> {
  return page.locator("button.row.multi").evaluateAll((rs) => rs.map((r) => r.id));
}

/** Presses on row `from`, moves mostly vertically to the centre of row `to`; the button stays down. */
async function pressAndDrag(page: Page, from: number, to: number) {
  const a = await centre(page, ROW(from));
  const b = await centre(page, ROW(to));
  await page.mouse.move(a.x, a.y);
  await page.mouse.down();
  await page.mouse.move(a.x + 1, a.y + Math.sign(b.y - a.y) * 8, { steps: 2 });
  await page.mouse.move(b.x, b.y, { steps: 8 });
}

test("a vertical drag selects the range live; the reading pane changes on release", async ({ page }) => {
  await inbox(page);
  await page.locator(ROW(0)).click();
  await expect(page.locator(ROW(0))).toHaveClass(/active/);
  await pressAndDrag(page, 1, 3);
  await expect.poll(() => selectedRows(page)).toEqual([ID(1), ID(2), ID(3)]);
  await expect(page.locator(".list-head.selecting h1")).toHaveText("3 selected");
  // No ghost: this is not a drag to a folder. The reading pane still shows the open message.
  await expect(page.locator(".drag-ghost")).toHaveCount(0);
  await expect(page.locator("#pane-reader .summary")).toHaveCount(0);
  // Back up past the pressed row: the range turns round.
  const up = await centre(page, ROW(0));
  await page.mouse.move(up.x, up.y, { steps: 6 });
  await expect.poll(() => selectedRows(page)).toEqual([ID(0), ID(1)]);
  const down = await centre(page, ROW(4));
  await page.mouse.move(down.x, down.y, { steps: 10 });
  await page.mouse.up();
  await expect.poll(() => selectedRows(page)).toEqual([ID(1), ID(2), ID(3), ID(4)]);
  await expect(page.locator("#pane-reader .summary")).toHaveCount(1);
  await expect(page.locator(".viewport [role='status']")).toHaveText("4 messages selected");
});

test("released on the pressed row, a drag opens that message like a click", async ({ page }) => {
  await inbox(page);
  await pressAndDrag(page, 2, 3);
  const back = await centre(page, ROW(2));
  await page.mouse.move(back.x, back.y, { steps: 6 });
  await page.mouse.up();
  await expect(page.locator(ROW(2))).toHaveClass(/active/);
  await expect(page.locator("#pane-reader .summary")).toHaveCount(0);
});

test("the range passes through a day header, which splits the block", async ({ page }) => {
  await inbox(page);
  await pressAndDrag(page, 3, 6);
  await page.mouse.up();
  await expect.poll(() => selectedRows(page)).toEqual([ID(3), ID(4), ID(5), ID(6)]);
  // Rows 3 and 4 form one block, rows 5 and 6 another below the header.
  const look = await page.evaluate((ids) =>
    ids.map((id) => {
      const r = document.getElementById(id)!;
      return { start: r.classList.contains("run-start"), end: r.classList.contains("run-end") };
    }), [ID(3), ID(4), ID(5), ID(6)]);
  expect(look).toEqual([
    { start: true, end: false },
    { start: false, end: true },
    { start: true, end: false },
    { start: false, end: true },
  ]);
});

test("option C: rounded only at the ends, hairlines inside in --line-selected, focus ring always rounded", async ({ page }) => {
  await inbox(page);
  await pressAndDrag(page, 0, 2);
  await page.mouse.up();
  const style = await page.evaluate((ids) => {
    const probe = document.createElement("div");
    probe.style.color = "var(--line-selected)";
    document.querySelector(".viewport")!.append(probe);
    const line = getComputedStyle(probe).color;
    probe.remove();
    return {
      line,
      rows: ids.map((id) => {
        const r = document.getElementById(id)!;
        const cs = getComputedStyle(r);
        return { tl: cs.borderTopLeftRadius, bl: cs.borderBottomLeftRadius, hairline: getComputedStyle(r, "::before").borderTopColor };
      }),
      after: getComputedStyle(document.getElementById(ids[2]!.replace(/\d+$/, (n) => String(Number(n) + 1)))!, "::before").borderTopColor,
    };
  }, [ID(0), ID(1), ID(2)]);
  expect(style.rows[0]).toMatchObject({ tl: "8px", bl: "0px" });
  expect(style.rows[1]).toMatchObject({ tl: "0px", bl: "0px", hairline: style.line });
  expect(style.rows[2]).toMatchObject({ tl: "0px", bl: "8px", hairline: style.line });
  // The hairline under the block is hidden.
  expect(style.after).toBe("rgba(0, 0, 0, 0)");
  // The focus frame keeps its 8 px corners in the middle of a block, where the row's own are square.
  // (Read from the style sheet: a focus given by a script is not :focus-visible in WebKit.)
  const ring = await page.evaluate(() => {
    for (const sheet of Array.from(document.styleSheets)) {
      for (const rule of Array.from(sheet.cssRules)) {
        if (rule instanceof CSSStyleRule && /\.row[^ ,]*:focus-visible::after/.test(rule.selectorText)) return rule.style.borderRadius;
      }
    }
    return null;
  });
  expect(ring).toBe("var(--radius-md)");
});

test("Escape during the drag gives back the selection from before the press", async ({ page }) => {
  await inbox(page);
  await page.locator(ROW(0)).click();
  await page.locator(ROW(4)).click({ modifiers: ["Meta"] });
  await expect.poll(() => selectedRows(page)).toEqual([ID(0), ID(4)]);
  await pressAndDrag(page, 1, 3);
  await expect.poll(() => selectedRows(page)).toEqual([ID(1), ID(2), ID(3)]);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect.poll(() => selectedRows(page)).toEqual([ID(0), ID(4)]);
  await expect(page.locator(".list-head.selecting h1")).toHaveText("2 selected");
});

test("Cmd+drag adds a range; Cmd+drag from a selected row takes it out", async ({ page }) => {
  await inbox(page);
  await page.locator(ROW(0)).click();
  await page.locator(ROW(6)).click({ modifiers: ["Meta"] });
  await page.keyboard.down("Meta");
  await pressAndDrag(page, 2, 4);
  await page.mouse.up();
  await page.keyboard.up("Meta");
  await expect.poll(() => selectedRows(page)).toEqual([ID(0), ID(2), ID(3), ID(4), ID(6)]);
  await page.keyboard.down("Meta");
  await pressAndDrag(page, 3, 4);
  await page.mouse.up();
  await page.keyboard.up("Meta");
  await expect.poll(() => selectedRows(page)).toEqual([ID(0), ID(2), ID(6)]);
});

test("Shift+drag runs from the existing anchor", async ({ page }) => {
  await inbox(page);
  await page.locator(ROW(1)).click();
  await page.keyboard.down("Shift");
  await pressAndDrag(page, 3, 4);
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await expect.poll(() => selectedRows(page)).toEqual([ID(1), ID(2), ID(3), ID(4)]);
});

test("the list scrolls while the pointer rests at its bottom edge", async ({ page }) => {
  await inbox(page);
  const box = (await page.locator(".viewport").boundingBox())!;
  await pressAndDrag(page, 1, 2);
  await page.mouse.move(box.x + box.width / 2, box.y + box.height - 5, { steps: 6 });
  await expect.poll(() => page.locator(".viewport").evaluate((v) => v.scrollTop)).toBeGreaterThan(200);
  const n = (await selectedRows(page)).length;
  expect(n).toBeGreaterThan(5);
  // Out of the band it stops.
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 4 });
  const at = await page.locator(".viewport").evaluate((v) => v.scrollTop);
  await page.waitForTimeout(300);
  expect(await page.locator(".viewport").evaluate((v) => v.scrollTop)).toBe(at);
  await page.mouse.up();
});

test("a sideways drag still moves the message to a folder", async ({ page }) => {
  await inbox(page);
  const from = await centre(page, ROW(1));
  const to = await centre(page, "button[data-folder='6']");
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x - 12, from.y + 2, { steps: 3 });
  await page.mouse.move(to.x, to.y, { steps: 12 });
  await expect(page.locator(".drag-ghost")).toHaveCount(1);
  expect(await selectedRows(page)).toEqual([]);
  await page.mouse.up();
  await expect(page.locator(ROW(1))).toHaveCount(0);
  expect((await calls(page)).some((m) => m === "moveConversation" || m === "moveEmail")).toBe(true);
});

test("Shift+End, Shift+Home and Shift+Page Down extend the selection in the list", async ({ page }) => {
  await inbox(page);
  await page.locator(ROW(2)).click();
  await page.keyboard.press("Shift+PageDown");
  const page1 = await selectedRows(page);
  expect(page1[0]).toBe(ID(2));
  expect(page1.length).toBeGreaterThan(3);
  await page.keyboard.press("Shift+Home");
  await expect.poll(() => selectedRows(page)).toEqual([ID(0), ID(1), ID(2)]);
  // Every row loaded at the key press, from the anchor (row 2) on; more load once the end is in view.
  const loaded = await page.evaluate(() => Number(document.querySelector("button.row")?.parentElement?.getAttribute("aria-setsize")));
  await page.keyboard.press("Shift+End");
  await expect(page.locator(".list-head.selecting h1")).toHaveText(`${loaded - 2} selected`);
});
