/**
 * Card ux-75: code and quoted text never make a message wider than the
 * reading pane, and a message that is still wider (a fixed-width table, a
 * large picture) scrolls sideways inside its own frame. Each synthetic body
 * is opened in the reading pane through the stub (`__nomailerStubBody`). The
 * frame style is the stub's copy of the core's `FRAME_STYLE`; the shell checks
 * (`apps/desktop/tests/shell.rs`) measure the core's own in WKWebView. The
 * bodies here do not pass through the core's sanitizer, so their `style`
 * attributes are written as the sanitizer writes them out
 * (`name:value;name:value`). All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

const token = "x".repeat(40) + "/" + "abcdefghij".repeat(30);
const line = "const value = someFunction(" + "argument, ".repeat(30) + ");";

/** Visual Studio Code's clipboard HTML: a `white-space: pre` block of coloured spans, one `div` per line. */
const vsCode =
  `<div style="color:#cccccc;background-color:#1f1f1f;font-family:Menlo, Monaco, 'Courier New', monospace;font-weight:normal;font-size:12px;line-height:18px;white-space:pre">` +
  `<div><span style="color:#569cd6">function</span><span style="color:#cccccc"> </span><span style="color:#dcdcaa">example</span><span style="color:#cccccc">() {</span></div>` +
  `<div><span style="color:#cccccc">    ${line}</span></div>` +
  `<div><span style="color:#ce9178">    "${token}"</span></div>` +
  `<div><span style="color:#cccccc">}</span></div></div>`;

/**
 * A newsletter laid out in fixed-width tables, with a single-cell table holding a link around
 * inline code: one string of 130 characters without spaces, which stretched every table around it.
 */
const newsletter = (width: number) =>
  `<table width="${width}" align="center" style="min-width:${width}px;width:${width}px"><tr><td>` +
  `<table width="${width - 80}" style="max-width:${width}px;width:${width - 80}px"><tr><td style="color:#455a64;font-size:14px;line-height:24px">` +
  `<p>An update about your plan.</p><ul><li>First change.</li><li>Second change.</li></ul>` +
  `<table bgcolor="#f5f5f5" cellpadding="8"><tr><td style="border:solid #000000 0.1px;color:#808080">` +
  `<a href="https://example.test/" style="text-decoration:none;color:#898989"><code>${"abcdefghij".repeat(13)}</code></a>` +
  `</td></tr></table><p>Thank you.</p></td></tr></table></td></tr></table>`;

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
  "a newsletter of fixed-width tables with a long string of inline code in a single-cell table": newsletter(420),
  "code copied from Visual Studio Code": vsCode,
  "Visual Studio Code's code in a quote": `<blockquote type="cite">${vsCode}</blockquote>`,
  "inline monospace text with white-space: pre": `<p>See <span style="font-family:Consolas, monospace;white-space:pre">${line}</span> above.</p>`,
  "a block with white-space: nowrap": `<div style="white-space:nowrap">${line}</div>`,
  "a fixed-width table holding a white-space: pre block":
    `<table width="420"><tr><td><div style="font-family:monospace;white-space:pre">${line}</div></td></tr></table>`,
};

/** Messages still wider than the pane after wrapping: they scroll sideways in their frame. */
const stillWide: Record<string, string> = {
  "a fixed-width newsletter table": `<table width="1400"><tr><td>Newsletter column one</td><td>Column two</td></tr></table>`,
  "a nowrap table cell": `<table><tr><td style="white-space:nowrap">Total due ${"and more ".repeat(40)}</td></tr></table>`,
  "a large picture": `<img width="1600" height="40" alt="Banner" src="data:image/gif;base64,R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==">`,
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

test("ux-75: a nowrap label in a newsletter table stays on one line", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 800 });
  const prose = "A long description of the offer that fills the rest of the row. ".repeat(12);
  const frame = await open(
    page,
    `<table width="100%"><tr><td><div style="white-space:nowrap">Only 9.99 today</div></td><td>${prose}</td></tr></table>` +
      `<p>Call <span style="white-space:nowrap">0100 555 0100</span> now.</p>`,
  );
  const lines = await frame.evaluate((f) => {
    const doc = (f as HTMLIFrameElement).contentDocument!;
    return [...doc.querySelectorAll("div, span")].map((e) => e.getClientRects().length);
  });
  expect(lines).toEqual([1, 1]);
  const w = await widths(frame);
  expect(w.scroll).toBeLessThanOrEqual(w.client);
});

test("ux-75: VS Code's code keeps its spaces and colours while it wraps", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 800 });
  const frame = await open(page, vsCode);
  const look = await frame.evaluate((f) => {
    const doc = (f as HTMLIFrameElement).contentDocument!;
    const block = doc.querySelector("div")!;
    const keyword = doc.querySelector("span")!;
    return {
      collapse: getComputedStyle(block).whiteSpaceCollapse,
      colour: getComputedStyle(keyword).color,
      indent: doc.querySelectorAll("div > div")[1]!.textContent!.startsWith("    const"),
    };
  });
  expect(look.collapse).toBe("preserve");
  expect(look.colour).toBe("rgb(86, 156, 214)");
  expect(look.indent).toBe(true);
});

test("ux-75: a short message has nothing to scroll sideways", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 800 });
  const frame = await open(page, "<p>Hello there.</p>");
  const w = await widths(frame);
  expect(w.scroll).toBeLessThanOrEqual(w.client);
});

for (const [name, body] of Object.entries(stillWide)) {
  test(`ux-75: ${name} scrolls sideways inside its frame, and the wheel still scrolls the pane`, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 500 });
    const filler = "<p>A line of the message that makes it taller than the pane.</p>".repeat(30);
    const frame = await open(page, body + filler);
    // The frame is as tall as its document: nothing is cut off at the bottom.
    await expect
      .poll(() =>
        frame.evaluate((f) => {
          const root = (f as HTMLIFrameElement).contentDocument!.documentElement;
          return f.clientHeight >= root.offsetHeight && f.clientHeight > 1000;
        }),
      )
      .toBe(true);
    const w = await widths(frame);
    expect(w.scroll, JSON.stringify(w)).toBeGreaterThan(w.client);
    const box = (await frame.boundingBox())!;
    const reader = page.locator("article.reader");
    const visibleTop = Math.max(box.y, (await reader.boundingBox())!.y) + 40;
    await page.mouse.move(box.x + box.width / 2, visibleTop);
    // A sideways wheel scrolls the message inside its frame.
    await page.mouse.wheel(200, 0);
    await expect
      .poll(() => frame.evaluate((f) => (f as HTMLIFrameElement).contentWindow!.scrollX))
      .toBeGreaterThan(0);
    // A vertical wheel over the same frame still scrolls the reading pane.
    const before = await reader.evaluate((r) => r.scrollTop);
    await page.mouse.wheel(0, 400);
    await expect.poll(() => reader.evaluate((r) => r.scrollTop)).toBeGreaterThan(before);
  });
}

test("ux-75: a white-space: pre cell beside a description keeps its line", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 800 });
  const prose = "A long description of the item that fills the rest of the row. ".repeat(12);
  const frame = await open(
    page,
    `<table width="100%"><tr><td style="white-space:pre">$ 1,299.00</td><td>${prose}</td></tr>` +
      `<tr><td><span style="white-space:pre">10:30 AM</span></td><td>${prose}</td></tr></table>`,
  );
  const lines = await frame.evaluate((f) => {
    const doc = (f as HTMLIFrameElement).contentDocument!;
    const range = doc.createRange();
    return [doc.querySelector("td")!, doc.querySelector("span")!].map((e) => {
      range.selectNodeContents(e);
      return new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size;
    });
  });
  expect(lines).toEqual([1, 1]);
});
