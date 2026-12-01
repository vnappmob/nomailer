/**
 * Card ux-75: code and quoted text never make a message wider than the
 * reading pane. Each synthetic body is opened in the reading pane through the
 * stub (`__nomailerStubBody`), and the frame's document must not scroll
 * sideways. The frame style is the stub's copy of the core's `FRAME_STYLE`;
 * the shell checks (`apps/desktop/tests/shell.rs`) measure the core's own in
 * WKWebView. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

const token = "x".repeat(40) + "/" + "abcdefghij".repeat(30);
const line = "const value = someFunction(" + "argument, ".repeat(30) + ");";

const cases: Record<string, string> = {
  "nested quotes with a long preformatted line":
    `<p>Hi</p><blockquote><blockquote><blockquote><pre>${line}\n${token}</pre></blockquote></blockquote></blockquote>`,
  "inline code without spaces": `<p>Run <code>${token}</code> now.</p>`,
  "a fixed-width table holding preformatted text":
    `<table width="420" cellpadding="0"><tr><td><pre>${line}</pre></td></tr></table>`,
  "inline code in a fixed-width table": `<table width="420"><tr><td>See <code>${line}</code></td></tr></table>`,
  "a Gmail quote": `<div dir="ltr">Reply</div><div class="gmail_quote"><div class="gmail_attr">On Monday, a.sender@example.test wrote:</div><blockquote class="gmail_quote" style="margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex"><pre>${line}</pre><code>${token}</code></blockquote></div>`,
  "an Apple Mail or Outlook quote": `<blockquote type="cite"><div><code>${token}</code></div><pre>${token}</pre></blockquote>`,
  "the message's sheet sets white-space: pre":
    `<style>.nm-mail pre{white-space:pre;font-family:monospace}</style><div class="nm-mail"><blockquote><pre>${line}</pre></blockquote></div>`,
  "a white-space: pre attribute": `<blockquote><pre style="white-space:pre">${line}</pre></blockquote>`,
  "the message's sheet sets nowrap on code":
    `<style>.nm-mail code{white-space:nowrap}</style><div class="nm-mail"><p><code>${line}</code></p></div>`,
};

async function open(page: Page, body: string) {
  await page.addInitScript((b) => {
    window.__nomailerStubBody = b;
  }, body);
  await page.goto("/");
  await page.locator("button.row").first().click();
  const frame = page.locator("article.reader iframe.body");
  await expect(frame).toBeVisible();
  await expect
    .poll(() => frame.evaluate((f) => (f as HTMLIFrameElement).contentDocument?.readyState))
    .toBe("complete");
  return frame;
}

/** The frame's document width beside its visible width. */
const widths = (frame: ReturnType<Page["locator"]>) =>
  frame.evaluate((f) => {
    const root = (f as HTMLIFrameElement).contentDocument!.documentElement;
    return { scroll: root.scrollWidth, client: root.clientWidth };
  });

for (const width of [1280, 900]) {
  for (const [name, body] of Object.entries(cases)) {
    test(`ux-75: ${name} stays inside the pane at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 800 });
      const frame = await open(page, body);
      const w = await widths(frame);
      expect(w.client).toBeGreaterThan(200);
      expect(w.scroll, JSON.stringify(w)).toBeLessThanOrEqual(w.client);
    });
  }
}

test("ux-75: short code in a table column is not broken mid-word", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 800 });
  const prose = "A long explanation of the setting that fills the rest of the row. ".repeat(12);
  const frame = await open(
    page,
    `<table width="100%"><tr><td><code>max_retries</code></td><td>${prose}</td></tr></table>`,
  );
  const lines = await frame.evaluate(
    (f) => (f as HTMLIFrameElement).contentDocument!.querySelector("code")!.getClientRects().length,
  );
  expect(lines).toBe(1);
});

test("ux-75: ordinary mail keeps its layout", async ({ page }) => {
  const frame = await open(
    page,
    `<p>Hello there.</p><pre style="white-space:pre">short  line</pre>` +
      `<p>Use <code>a  b</code> here.</p><blockquote id="q">Quoted text.</blockquote>` +
      `<table width="100%"><tr><td>cell</td></tr></table>`,
  );
  const look = await frame.evaluate((f) => {
    const doc = (f as HTMLIFrameElement).contentDocument!;
    const pre = doc.querySelector("pre")!;
    const code = doc.querySelector("code")!;
    const quote = doc.querySelector("blockquote")!;
    const lineHeight = parseFloat(getComputedStyle(pre).lineHeight) || 20;
    return {
      // A short preformatted line keeps its spaces and stays on one line.
      preText: pre.textContent,
      preOneLine: pre.getBoundingClientRect().height < lineHeight * 1.6,
      // Inline code still collapses spaces as HTML does.
      codeCollapses: getComputedStyle(code).whiteSpaceCollapse !== "preserve",
      quoteMargin: getComputedStyle(quote).marginLeft,
      bodyMargin: getComputedStyle(doc.body).marginLeft,
      font: getComputedStyle(doc.body).fontFamily,
    };
  });
  expect(look.preText).toBe("short  line");
  expect(look.preOneLine).toBe(true);
  expect(look.codeCollapses).toBe(true);
  expect(look.quoteMargin).toBe("40px");
  expect(look.bodyMargin).toBe("28px");
  expect(look.font).toContain("system-ui");
});
