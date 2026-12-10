/**
 * Card ux-119: the command bar follows the approved screens (#mail-main,
 * #md-pane): after the module's commands a flexible space pushes the trailing
 * group (My Day and More in Mail) to the right edge, at every width, and the
 * space is zero when the bar is cut. My Day uses the `today` icon and is
 * pressed while its pane is open, docked or over the reading pane.
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen, pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
  await pinClock(page);
});

const MODULES = [
  { module: null, toolbar: "Mail commands", trailing: ["My Day", "More"] },
  { module: "Calendar", toolbar: "Calendar commands", trailing: ["Print", "Export", "Reminders", "More"] },
  { module: "Contacts", toolbar: "Contact commands", trailing: ["Export", "Export card"] },
] as const;

async function open(page: Page, width: number, m: (typeof MODULES)[number]) {
  await page.setViewportSize({ width, height: 860 });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  if (m.module) await page.getByRole("button", { name: m.module }).first().click();
  await expect(page.getByRole("toolbar", { name: m.toolbar })).toBeVisible();
}

type Layout = { labels: string[]; rights: number[]; lefts: number[]; barRight: number; scroll: number; client: number; pageScroll: number };

/** The visible buttons of the bar in order, with their edges, and the bar's content edge. */
async function layout(page: Page, toolbar: string): Promise<Layout> {
  return page.getByRole("toolbar", { name: toolbar }).evaluate((bar) => {
    const r = bar.getBoundingClientRect();
    const visible = [...bar.querySelectorAll<HTMLElement>("button")].filter((b) => b.offsetParent !== null);
    return {
      labels: visible.map((b) => b.querySelector(".text")?.textContent?.trim() ?? ""),
      rights: visible.map((b) => b.getBoundingClientRect().right),
      lefts: visible.map((b) => b.getBoundingClientRect().left),
      barRight: r.right - parseFloat(getComputedStyle(bar).paddingRight),
      scroll: bar.scrollWidth,
      client: bar.clientWidth,
      pageScroll: document.documentElement.scrollWidth,
    };
  });
}

for (const m of MODULES) {
  for (const width of [1600, 1280, 900]) {
    test(`${m.module ?? "Mail"} at ${width} px: the trailing group sits flush right, nothing scrolls`, async ({ page }) => {
      await open(page, width, m);
      const l = await layout(page, m.toolbar);
      expect(l.scroll).toBeLessThanOrEqual(l.client);
      expect(l.pageScroll).toBeLessThanOrEqual(width);
      // The last visible button ends at the bar's content edge.
      expect(Math.abs(l.rights[l.rights.length - 1] - l.barRight)).toBeLessThan(1);
      if (m.module === null) {
        // My Day and More always stay, at the end, side by side.
        expect(l.labels.slice(-2)).toEqual(["My Day", "More"]);
        const myDay = l.labels.length - 2;
        const gap = l.lefts[myDay + 1] - l.rights[myDay];
        expect(gap).toBeLessThan(8);
      } else {
        const shown = m.trailing.filter((t) => l.labels.includes(t));
        expect(l.labels.slice(-shown.length)).toEqual(shown);
      }
    });
  }
}

test("Mail at 1600 px: free space sits between Automatic replies and My Day", async ({ page }) => {
  await open(page, 1600, MODULES[0]);
  const l = await layout(page, "Mail commands");
  const auto = l.labels.indexOf("Automatic replies");
  expect(auto).toBe(l.labels.length - 3);
  expect(l.lefts[auto + 1] - l.rights[auto]).toBeGreaterThan(100);
});

test("Mail at 900 px: the bar is cut, so the space before My Day is no wider than the gap", async ({ page }) => {
  await open(page, 900, MODULES[0]);
  const more = page.getByRole("toolbar", { name: "Mail commands" }).locator("button.more");
  await expect(more.locator(".count")).toBeVisible();
  const l = await layout(page, "Mail commands");
  const myDay = l.labels.indexOf("My Day");
  // Less than the narrowest command (52 px) needs with a group separator and its gaps: had it fitted, it would be in the bar.
  // With the New split arrow (card ux-120) the first command cut at 900 px starts a group (Unread).
  const sep = await page
    .getByRole("toolbar", { name: "Mail commands" })
    .locator(".sep")
    .first()
    .evaluate((s) => s.getBoundingClientRect().width + parseFloat(getComputedStyle(s).marginLeft) + parseFloat(getComputedStyle(s).marginRight));
  expect(l.lefts[myDay] - l.rights[myDay - 1]).toBeLessThan(52 + sep + 2 * 4);
});

test("My Day uses the today icon and is pressed while its pane is open, docked or over the reading pane", async ({ page }) => {
  const button = page.locator('[data-command="myDay"]');
  await open(page, 1600, MODULES[0]);
  // The approved icon: a calendar with a dot, not the plain calendar.
  await expect(button.locator("svg circle")).toHaveCount(1);
  await expect(button).toHaveAttribute("aria-pressed", "false");
  const idle = await button.evaluate((b) => getComputedStyle(b).backgroundColor);
  await button.click();
  await expect(page.locator("aside.myday")).toHaveAttribute("data-myday", "dock");
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await page.mouse.move(5, 5);
  const on = await button.evaluate((b) => getComputedStyle(b).backgroundColor);
  expect(on).not.toBe(idle);
  await button.click();
  await expect(button).toHaveAttribute("aria-pressed", "false");

  await page.setViewportSize({ width: 1280, height: 860 });
  await button.click();
  await expect(page.locator("aside.myday")).toHaveAttribute("data-myday", "overlay");
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  await expect(page.locator("aside.myday")).toHaveCount(0);
  await expect(button).toHaveAttribute("aria-pressed", "false");
});
