/**
 * Card ux-67: the bigger New message button in the Ribbon command bar
 * (mockup "mail-newmsg-b") and the command bar collapsing into More instead of
 * scrolling. Mail, Calendar and Contacts, Ribbon and Simplified.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock, noAutoOpen } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

const BAR = '.work [role="toolbar"][aria-label$="commands"]';
const MODULES = [
  { name: "Mail", module: null, toolbar: "Mail commands", primary: "New message" },
  { name: "Calendar", module: "Calendar", toolbar: "Calendar commands", primary: "New event" },
  { name: "Contacts", module: "Contacts", toolbar: "Contact commands", primary: "New contact" },
] as const;

async function open(page: Page, m: (typeof MODULES)[number]) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  if (m.module) await page.getByRole("button", { name: m.module }).first().click();
  await expect(page.getByRole("toolbar", { name: m.toolbar })).toBeVisible();
}

type State = {
  scrollWidth: number;
  clientWidth: number;
  pageScroll: number;
  shown: string[];
  outside: string[];
  more: { shown: boolean; count: string | null } | null;
};

/** What the bar shows right now: the labels of the visible buttons, any that stick out, the badge on More. */
async function state(page: Page): Promise<State> {
  return page.evaluate((sel) => {
    const bar = document.querySelector<HTMLElement>(sel)!;
    const raw = bar.getBoundingClientRect();
    // The buttons stay inside the bar's padding, not only inside its edge.
    const pad = parseFloat(getComputedStyle(bar).paddingRight);
    const box = { left: raw.left, right: raw.right - pad };
    const visible = [...bar.querySelectorAll<HTMLElement>("button")].filter((b) => b.offsetParent !== null);
    const label = (b: HTMLElement) => b.querySelector(".text")?.textContent?.trim() ?? "";
    const more = bar.querySelector<HTMLElement>("button.more");
    return {
      scrollWidth: bar.scrollWidth,
      clientWidth: bar.clientWidth,
      pageScroll: document.documentElement.scrollWidth,
      shown: visible.map(label),
      outside: visible.filter((b) => b.getBoundingClientRect().right > box.right + 0.5 || b.getBoundingClientRect().left < box.left - 0.5).map(label),
      more: more ? { shown: more.offsetParent !== null, count: more.querySelector(".count")?.textContent ?? null } : null,
    };
  }, BAR);
}

test("Ribbon: the primary button is 40 px high with a 14 px label, centred; Simplified keeps the control height", async ({ page }) => {
  for (const m of MODULES) {
    await open(page, m);
    const geometry = () =>
      page.evaluate((sel) => {
        const bar = document.querySelector<HTMLElement>(sel)!;
        const b = bar.querySelector<HTMLElement>("button.primary")!;
        const r = b.getBoundingClientRect();
        const bb = bar.getBoundingClientRect();
        const icon = b.querySelector("svg")!.getBoundingClientRect();
        return {
          height: r.height,
          font: parseFloat(getComputedStyle(b).fontSize),
          icon: icon.width,
          centre: r.top + r.height / 2 - (bb.top + (bb.height - 1) / 2),
          control: parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--control-h")),
        };
      }, BAR);
    const ribbon = await geometry();
    expect(ribbon, m.name).toMatchObject({ height: 40, font: 14, icon: 18 });
    expect(Math.abs(ribbon.centre), m.name).toBeLessThan(1);
    await page.evaluate(() => document.documentElement.setAttribute("data-command-bar", "simplified"));
    const simple = await geometry();
    expect(simple.height, m.name).toBe(simple.control);
    expect(simple.font, m.name).toBe(13);
    expect(simple.icon, m.name).toBe(16);
  }
});

for (const m of MODULES) {
  for (const form of ["ribbon", "simplified"] as const) {
    test(`${m.name}, ${form}: the bar never scrolls or clips at any width, and commands return as it widens`, async ({ page }) => {
      await page.addInitScript((f) => localStorage.setItem("commandBar", f), form);
      await page.setViewportSize({ width: 1400, height: 800 });
      await open(page, m);
      let previous = -1;
      for (const width of [1400, 1100, 900, 760, 640, 540, 460]) {
        await page.setViewportSize({ width, height: 800 });
        await expect.poll(async () => (await state(page)).scrollWidth <= (await state(page)).clientWidth, { message: `${width}` }).toBe(true);
        const s = await state(page);
        const where = `${m.name} ${form} at ${width}: ${s.shown.join(", ")}`;
        expect(s.pageScroll, where).toBeLessThanOrEqual(width);
        expect(s.outside, where).toEqual([]);
        expect(s.shown[0], where).toBe(m.primary);
        if (m.name !== "Contacts") expect(s.more?.shown, where).toBe(true);
        // Narrowing never brings a command back.
        if (previous >= 0) expect(s.shown.length, where).toBeLessThanOrEqual(previous);
        previous = s.shown.length;
        if (s.more?.count) expect(s.more.shown, where).toBe(true);
      }
      expect(previous, "the narrowest window still shows New and More").toBeGreaterThanOrEqual(1);
      // Widening again restores the full bar.
      await page.setViewportSize({ width: 2400, height: 800 });
      await expect.poll(async () => (await state(page)).more?.count ?? null).toBeNull();
    });
  }
}

test("Mail: More lists the hidden commands in bar order, then its own items", async ({ page }) => {
  await page.setViewportSize({ width: 760, height: 800 });
  await open(page, MODULES[0]);
  await expect.poll(async () => (await state(page)).more?.count).not.toBeNull();
  const s = await state(page);
  const hiddenCount = Number(s.more!.count);
  expect(hiddenCount).toBeGreaterThan(0);
  // Bar order; the commands that left are the last ones of it, Sync apart (it leaves last).
  const order = ["Sync", "Delete", "Archive", "Move to", "Reply", "Reply all", "Forward", "Unread", "Flag", "Snooze", "Pin", "Rules", "Automatic replies"];
  const gone = order.filter((l) => !s.shown.includes(l));
  expect(gone.length).toBe(hiddenCount);
  const nonSync = order.filter((l) => l !== "Sync");
  const goneNonSync = gone.filter((l) => l !== "Sync");
  expect(goneNonSync).toEqual(nonSync.slice(nonSync.length - goneNonSync.length));
  await page.locator(`${BAR} button.more`).click();
  const menu = page.getByRole("menu", { name: "More commands" });
  const labels = await menu.locator("button .text").allTextContents();
  // The hidden commands come first, in bar order, then a separator, then More's own items.
  expect(labels.slice(0, hiddenCount)).toEqual(gone);
  expect(labels[hiddenCount]).not.toBe(gone[gone.length - 1]);
  expect(labels.some((t) => t.startsWith("Settings"))).toBe(true);
  await expect(menu.locator('[role="separator"]')).toHaveCount(1);
  // Sync is not listed twice.
  expect(labels.filter((t) => t === "Sync" || t === "Syncing…").length).toBe(gone.includes("Sync") ? 1 : 1);
  // Each hidden command has its icon.
  expect(await menu.locator(".glyph svg").count()).toBe(hiddenCount);
  // Every label starts at the same x, with or without an icon or a check mark.
  const lefts = await menu.locator("button .text").evaluateAll((els) =>
    els.map((el) => {
      const node = [...el.childNodes].reverse().find((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim());
      const range = document.createRange();
      range.selectNodeContents(node!);
      return range.getBoundingClientRect().left;
    }),
  );
  expect(lefts.length).toBeGreaterThan(hiddenCount);
  expect(Math.max(...lefts) - Math.min(...lefts), `label edges ${lefts}`).toBeLessThanOrEqual(1);
});

test("Mail: a hidden command's shortcut still works, and its menu line runs it", async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 800 });
  await open(page, MODULES[0]);
  await expect.poll(async () => (await state(page)).shown.includes("Flag")).toBe(false);
  await page.locator("button.row").first().click();
  await page.keyboard.press("Insert");
  await expect.poll(() => calls(page)).toContain("setConversationFlagged");
  // The same command from More.
  const before = (await calls(page)).filter((c) => c === "setConversationFlagged").length;
  await page.locator(`${BAR} button.more`).click();
  await page.getByRole("menuitemcheckbox", { name: /Flag/ }).click();
  await expect.poll(async () => (await calls(page)).filter((c) => c === "setConversationFlagged").length).toBe(before + 1);
});

test("Calendar: the views and Delete leave from the right, Sync last; More lists them", async ({ page }) => {
  await page.setViewportSize({ width: 600, height: 800 });
  await open(page, MODULES[1]);
  await expect.poll(async () => (await state(page)).more?.count).not.toBeNull();
  const s = await state(page);
  // Print, Export and Reminders go first (they are at the right end of the bar).
  expect(s.shown).not.toContain("Reminders");
  await page.locator(`${BAR} button.more`).click();
  const menu = page.getByRole("menu", { name: "More commands" });
  const labels = (await menu.getByRole("menuitem").allTextContents()).map((t) => t.trim());
  const at = (l: string) => labels.findIndex((t) => t.startsWith(l));
  expect(at("Reminders")).toBeGreaterThanOrEqual(0);
  expect(at("Print")).toBeLessThan(at("Export"));
  expect(at("Export")).toBeLessThan(at("Reminders"));
});

test("Contacts: More appears only when commands are hidden and lists them", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 800 });
  await open(page, MODULES[2]);
  await expect(page.locator(`${BAR} button.more`)).toBeHidden();
  await page.setViewportSize({ width: 520, height: 800 });
  await expect(page.locator(`${BAR} button.more`)).toBeVisible();
  await page.locator(`${BAR} button.more`).click();
  const menu = page.getByRole("menu", { name: "More commands" });
  const n = Number(await page.locator(`${BAR} button.more .count`).textContent());
  await expect(menu.getByRole("menuitem")).toHaveCount(n);
});

test("switching Ribbon and Simplified or the density recomputes the bar", async ({ page }) => {
  await page.setViewportSize({ width: 820, height: 800 });
  await open(page, MODULES[0]);
  const ribbon = await state(page);
  await page.evaluate(() => document.documentElement.setAttribute("data-command-bar", "simplified"));
  await expect.poll(async () => (await state(page)).shown.length).not.toBe(ribbon.shown.length);
  const simple = await state(page);
  expect(simple.scrollWidth).toBeLessThanOrEqual(simple.clientWidth);
  expect(simple.outside).toEqual([]);
  await page.evaluate(() => document.documentElement.setAttribute("data-command-bar", "ribbon"));
  await expect.poll(async () => (await state(page)).shown.length).toBe(ribbon.shown.length);
});
