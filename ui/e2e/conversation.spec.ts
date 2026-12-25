/**
 * Card ux-03, T1 and T2: the conversation view scrolls as one pane, with each
 * message as tall as its content, and keeps the user's expand choices. Uses
 * the stub's synthetic conversation (`__nomailerStubConversation`).
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";
import { expectMessageSandbox } from "./sandbox";

async function openConversation(page: Page, size: number, unread: number[] = []) {
  await page.addInitScript(([n, u]) => {
    window.__nomailerStubConversation = { size: n as number, unread: u as number[] };
  }, [size, unread] as const);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.locator(".thread")).toBeVisible();
}

const cards = (page: Page) => page.locator(".thread .card");
const heads = (page: Page) => page.locator(".thread .card .toggle");

test("T1: one scroll for the conversation, no scrollbar inside a message", async ({ page }) => {
  await openConversation(page, 3);
  await expect(page.locator(".thread iframe.body")).toHaveCount(3);
  // Each frame grows to its document, so nothing scrolls inside it.
  await expect
    .poll(() =>
      page.locator(".thread iframe.body").evaluateAll((frames) =>
        frames.every((f) => {
          const d = (f as HTMLIFrameElement).contentDocument;
          return !!d && d.readyState === "complete" && d.documentElement.scrollHeight <= f.clientHeight + 1 && f.clientHeight > 60;
        }),
      ),
    )
    .toBe(true);
  // Frames of different lengths have different heights (not one fixed height).
  const heights = await page.locator(".thread iframe.body").evaluateAll((fs) => fs.map((f) => f.clientHeight));
  expect(new Set(heights).size).toBe(3);
  // The conversation itself scrolls.
  const pane = await page.locator(".thread").evaluate((t) => ({ sh: t.scrollHeight, ch: t.clientHeight }));
  expect(pane.sh).toBeGreaterThan(pane.ch);
});

test("ux-04: the wheel over a message scrolls the conversation", async ({ page }) => {
  await openConversation(page, 3);
  const frame = page.locator(".thread iframe.body").first();
  await expect
    .poll(() => frame.evaluate((f) => (f as HTMLIFrameElement).contentDocument?.readyState === "complete" && f.clientHeight > 60))
    .toBe(true);
  // Neither the card around the frame (a scroll container, for its
  // `overflow: hidden`) nor the frame's document contains its overscroll:
  // either stops WebKit from passing the wheel on to the conversation.
  const overscroll = await frame.evaluate((f) => [
    getComputedStyle(f.closest(".card")!).overscrollBehaviorY,
    getComputedStyle((f as HTMLIFrameElement).contentDocument!.documentElement).overscrollBehaviorY,
  ]);
  expect(overscroll).toEqual(["auto", "auto"]);
  // A point of the pane that is over a message frame, and which way the
  // conversation can still scroll (it opens at its latest message).
  const thread = page.locator(".thread");
  const start = await thread.evaluate((t) => {
    const r = t.getBoundingClientRect();
    const x = r.left + r.width / 2;
    for (let y = r.top + 10; y < r.bottom - 10; y += 10) {
      if (document.elementFromPoint(x, y)?.tagName === "IFRAME") return { x, y, top: t.scrollTop };
    }
    return null;
  });
  expect(start).not.toBeNull();
  const down = start!.top === 0;
  await page.mouse.move(start!.x, start!.y);
  await page.mouse.wheel(0, down ? 300 : -300);
  await expect
    .poll(() => thread.evaluate((t, from) => Math.abs(t.scrollTop - from), start!.top))
    .toBeGreaterThan(0);
});

test("T1: the frame stays sandboxed: same origin for its height, never scripts", async ({ page }) => {
  await page.addInitScript(() => {
    const doc =
      "<!doctype html><html><head><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"></head>" +
      "<body><script>parent.__ran = 'script'</script><img src=\"x\" onerror=\"parent.__ran = 'handler'\"><p>Hello</p></body></html>";
    window.__nomailerStubOverrides = {
      loadMessage: () => ({ subject: "x", from: [], to: [], cc: [], date: 0, text: "", html: doc, blockedRemote: 0, remotePolicy: "block", attachments: [] }),
    };
  });
  await openConversation(page, 2);
  const frame = page.locator(".thread iframe.body").first();
  await expectMessageSandbox(frame);
  await expect(page.frameLocator(".thread iframe.body").first().locator("p")).toHaveText("Hello");
  await page.waitForTimeout(200);
  expect(await page.evaluate(() => (window as unknown as { __ran?: string }).__ran ?? null)).toBeNull();
});

test("T1: a long conversation loads and renders only the messages near the view", async ({ page }) => {
  const all = Array.from({ length: 50 }, (_, i) => i);
  await openConversation(page, 50, all);
  await expect(page.locator(".thread iframe.body").first()).toBeAttached();
  await page.waitForTimeout(500);
  const frames = await page.locator(".thread iframe.body").count();
  const loads = (await calls(page)).filter((m) => m === "loadMessage").length;
  expect(frames).toBeGreaterThan(0);
  expect(frames).toBeLessThan(20);
  expect(loads).toBeLessThan(20);
  // Scrolling to the end brings the rest in.
  await page.locator(".thread").evaluate((t) => t.scrollTo(0, t.scrollHeight));
  await expect(page.locator(".thread .card").last().locator("iframe.body")).toBeAttached();
});

test("T2: short conversations open fully expanded; longer ones expand the newest and the unread", async ({ page }) => {
  await openConversation(page, 6, [2]);
  const expanded = await heads(page).evaluateAll((hs) => hs.map((h) => h.getAttribute("aria-expanded")));
  expect(expanded).toEqual(["false", "false", "true", "false", "false", "true"]);
  // A collapsed message is one line: sender, snippet and date.
  await expect(cards(page).first().locator(".snippet")).toHaveText("Message 1 about the warehouse move.");
});

test("T2: the view opens at the first unread message", async ({ page }) => {
  await openConversation(page, 8, [5, 6]);
  await expect(page.locator(".thread iframe.body").first()).toBeAttached();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const t = document.querySelector(".thread")!;
        const card = document.querySelectorAll(".thread .card")[5]!;
        return Math.abs(card.getBoundingClientRect().top - t.getBoundingClientRect().top) < 24 && t.scrollTop > 0;
      }),
    )
    .toBe(true);
});

test("T2: expand and collapse choices survive visiting another conversation", async ({ page }) => {
  await openConversation(page, 6);
  await heads(page).nth(0).click(); // expand the oldest
  await heads(page).nth(5).click(); // collapse the newest
  await expect(heads(page).nth(0)).toHaveAttribute("aria-expanded", "true");
  await expect(heads(page).nth(5)).toHaveAttribute("aria-expanded", "false");
  // Another conversation, then back.
  await page.locator("button.row").nth(1).click();
  await expect(page.locator(".thread")).toHaveCount(0);
  await page.locator("button.row").first().click();
  await expect(heads(page).nth(0)).toHaveAttribute("aria-expanded", "true");
  await expect(heads(page).nth(5)).toHaveAttribute("aria-expanded", "false");
});

test("T2: Expand all and Collapse all, by button and by key", async ({ page }) => {
  await openConversation(page, 6);
  await page.getByRole("button", { name: "Expand all" }).click();
  await expect(page.locator(".thread .toggle[aria-expanded=true]")).toHaveCount(6);
  await page.getByRole("button", { name: "Collapse all" }).click();
  await expect(page.locator(".thread .toggle[aria-expanded=true]")).toHaveCount(0);
  await page.locator(".thread .toggle").first().focus();
  await page.keyboard.press(";");
  await expect(page.locator(".thread .toggle[aria-expanded=true]")).toHaveCount(6);
  await page.keyboard.press("Shift+:");
  await expect(page.locator(".thread .toggle[aria-expanded=true]")).toHaveCount(0);
  // The keys do nothing while typing.
  await page.getByLabel("Search mail, calendar and contacts").focus();
  await page.keyboard.press(";");
  await expect(page.locator(".thread .toggle[aria-expanded=true]")).toHaveCount(0);
});
