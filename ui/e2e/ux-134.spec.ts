/**
 * Card ux-134 (D115): the remote pictures of the original of a reply or
 * forward are kept as links. The composer shows an "image blocked" box and
 * requests nothing unless the core says they may be loaded.
 * Against the stub bridge with synthetic data; the picture host is answered
 * by the test.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

const HOST = "https://img.example.test";
const DOT = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);

type Fields = { bodyHtml: string; dropQuote?: boolean };
type Asked = { url: string; referer: string | undefined };

/** Every request to the picture host, answered with a picture. */
async function watchHost(page: Page): Promise<Asked[]> {
  const asked: Asked[] = [];
  await page.route(`${HOST}/**`, async (route) => {
    asked.push({ url: route.request().url(), referer: (await route.request().allHeaders())["referer"] });
    await route.fulfill({ contentType: "image/png", body: DOT });
  });
  return asked;
}

const saves = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as { method: string; args: unknown[] }[])
      .filter((c) => c.method === "saveDraft")
      .map((c) => c.args[1] as Fields),
  );

/** Saves, and returns the body of the save that follows. */
async function savedBody(page: Page): Promise<string> {
  const before = (await saves(page)).length;
  await page.keyboard.press("ControlOrMeta+s");
  await expect.poll(async () => (await saves(page)).length).toBeGreaterThan(before);
  return (await saves(page)).at(-1)!.bodyHtml;
}

const LOGO = `<img data-original-src="${HOST}/logo.png?a=1&amp;b=2" alt="Logo" width="200" height="60">`;

async function forward(page: Page, draft: Record<string, unknown>) {
  await pinClock(page);
  await page.addInitScript((fields) => {
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      createReply: {
        id: 300,
        accountId: 1,
        identityId: 1,
        to: "",
        cc: "",
        bcc: "",
        subject: "Fwd: Offers",
        quote: null,
        isReply: true,
        sending: false,
        ...fields,
      },
    };
  }, draft);
  await page.goto("/");
  await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Forward/ }).first().click();
  await expect(page.locator(".ProseMirror hr")).toHaveCount(1);
}

const HEADER = "<hr><p><strong>From:</strong> shop@example.test<br><strong>Subject:</strong> Offers</p>";
const simple = (showRemotePictures: boolean) => ({
  bodyHtml: `${HEADER}<p>Hello ${LOGO} world</p><p><img data-original-src="${HOST}/plain.png"></p>`,
  showRemotePictures,
});

/** A clipboard event the editor handles, on a clipboard of the test's own. */
async function clipboard(page: Page, type: "copy" | "cut" | "paste", html?: string) {
  await page.locator(".ProseMirror").evaluate(
    (el, { type, html }) => {
      const w = window as unknown as { testClipboard?: DataTransfer };
      const transfer = type === "paste" && html === undefined ? w.testClipboard! : new DataTransfer();
      if (html !== undefined) transfer.setData("text/html", html);
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(event, "clipboardData", { value: transfer });
      el.dispatchEvent(event);
      if (type !== "paste") w.testClipboard = transfer;
    },
    { type, html },
  );
}

test("blocked pictures are boxes of their size, load nothing and stay in the saved body", async ({ page }) => {
  const asked = await watchHost(page);
  await forward(page, simple(false));
  const boxes = page.locator(".ProseMirror .nm-picture-blocked");
  await expect(boxes).toHaveCount(2);
  await expect(boxes.first()).toHaveText("image blocked");
  await expect(page.getByRole("img", { name: "Image blocked: Logo" })).toBeVisible();
  const first = (await boxes.first().boundingBox())!;
  expect([Math.round(first.width), Math.round(first.height)]).toEqual([200, 60]);
  const second = (await boxes.nth(1).boundingBox())!;
  expect([Math.round(second.width), Math.round(second.height)]).toEqual([132, 34]);
  // The editor's own separator is an `img` without a source.
  await expect(page.locator(".ProseMirror img[src]")).toHaveCount(0);

  await page.locator(".ProseMirror > p").first().click();
  await page.keyboard.type("See below");
  const body = await savedBody(page);
  expect(body).toContain("See below");
  expect(body).toContain(`data-original-src="${HOST}/logo.png?a=1&amp;b=2"`);
  expect(body).toContain('width="200"');
  expect(body).toContain(`${HOST}/plain.png`);
  expect(body).not.toMatch(/\ssrc=/);
  expect(asked).toEqual([]);
});

test("a blocked picture is removed, undone, given alt text, cut and pasted with its address", async ({ page }) => {
  const asked = await watchHost(page);
  await forward(page, simple(false));
  const boxes = page.locator(".ProseMirror .nm-picture-blocked");
  const bar = page.getByRole("toolbar", { name: "Picture" });

  await boxes.first().click();
  await expect(bar).toBeVisible();
  await expect(bar.getByRole("button", { name: "Size" })).toHaveCount(0);
  await bar.getByRole("button", { name: "Remove" }).click();
  await expect(boxes).toHaveCount(1);
  expect(await savedBody(page)).not.toContain("logo.png");
  await page.keyboard.press("ControlOrMeta+z");
  await expect(boxes).toHaveCount(2);
  expect(await savedBody(page)).toContain("logo.png?a=1&amp;b=2");

  await boxes.first().click();
  await bar.getByRole("button", { name: "Alt text…" }).click();
  await page.getByRole("dialog").getByRole("textbox").fill("Shop logo");
  await page.getByRole("dialog").getByRole("button", { name: "OK" }).click();
  await expect(page.getByRole("img", { name: "Image blocked: Shop logo" })).toBeVisible();

  // Cut, saved without it, then pasted into another paragraph.
  await expect(bar).toBeVisible();
  await clipboard(page, "cut");
  await expect(boxes).toHaveCount(1);
  expect(await savedBody(page)).not.toContain("logo.png");
  await page.locator(".ProseMirror > p", { hasText: "Subject:" }).click();
  await clipboard(page, "paste");
  await expect(boxes).toHaveCount(2);
  const body = await savedBody(page);
  expect(body.indexOf("logo.png?a=1&amp;b=2")).toBeGreaterThan(0);
  expect(body.indexOf("logo.png")).toBeLessThan(body.indexOf("Hello"));
  expect(asked).toEqual([]);
});

test("pasted HTML brings no remote picture, marked or not, also when pictures are allowed", async ({ page }) => {
  const asked = await watchHost(page);
  await forward(page, simple(true));
  await expect.poll(() => asked.length).toBe(2);
  await page.locator(".ProseMirror > p").first().click();
  await clipboard(
    page,
    "paste",
    `<p>Pasted <b>text</b><img src="${HOST}/evil1.png"><img data-original-src="${HOST}/evil2.png"><IMG DATA-ORIGINAL-SRC="${HOST}/evil3.png"></p>`,
  );
  await expect(page.locator(".ProseMirror").getByText("Pasted text")).toBeVisible();
  // The paste options insert the clipboard again.
  await page.getByRole("button", { name: "Paste options" }).click();
  await page.getByRole("menuitemradio", { name: "Match destination formatting" }).click();
  const body = await savedBody(page);
  expect(body).toContain("Pasted");
  expect(body).not.toContain("evil");
  expect(asked.filter((a) => a.url.includes("evil"))).toEqual([]);
});

// Markup whose tree changes when it is written out and parsed again (QA of ux-134).
const MUTATING = `<p>PASTED</p><form><math><mtext></form><form><mglyph><style></math><img data-original-src="${HOST}/evil.png" width="100" height="40">`;

for (const how of ["paste", "drop"] as const) {
  test(`HTML that changes when parsed twice brings no remote picture (${how})`, async ({ page }) => {
    const asked = await watchHost(page);
    await forward(page, simple(true));
    await expect.poll(() => asked.length).toBe(2);
    await page.locator(".ProseMirror > p").first().click();
    if (how === "paste") {
      await clipboard(page, "paste", MUTATING);
    } else {
      await page.locator(".ProseMirror > p").first().evaluate((el, html) => {
        const transfer = new DataTransfer();
        transfer.setData("text/html", html);
        const r = el.getBoundingClientRect();
        const event = new MouseEvent("drop", { bubbles: true, cancelable: true, clientX: r.left + 5, clientY: r.top + 5 });
        Object.defineProperty(event, "dataTransfer", { value: transfer });
        el.dispatchEvent(event);
      }, MUTATING);
    }
    await expect(page.locator(".ProseMirror").getByText("PASTED")).toBeVisible();
    let body = await savedBody(page);
    expect(body).not.toContain("evil");
    if (how === "paste") {
      // The paste options insert the clipboard again.
      await page.getByRole("button", { name: "Paste options" }).click();
      await page.getByRole("menuitemradio", { name: "Match destination formatting" }).click();
      await page.keyboard.type("z");
      body = await savedBody(page);
      expect(body).toContain("PASTED");
      expect(body).not.toContain("evil");
    }
    expect(asked.filter((a) => a.url.includes("evil"))).toEqual([]);
    // The message's own pictures are untouched.
    expect(body).toContain("logo.png");
  });
}

test("allowed pictures load without a Referer and are saved without a source", async ({ page }) => {
  const asked = await watchHost(page);
  await forward(page, simple(true));
  const img = page.locator(".ProseMirror img").first();
  await expect.poll(() => img.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(1);
  await expect(page.locator(".nm-picture-blocked")).toHaveCount(0);
  expect(asked.map((a) => a.url).sort()).toEqual([`${HOST}/logo.png?a=1&b=2`, `${HOST}/plain.png`]);
  expect(asked.map((a) => a.referer)).toEqual([undefined, undefined]);
  await page.locator(".ProseMirror > p").first().click();
  await page.keyboard.type("x");
  const body = await savedBody(page);
  expect(body).toContain(`data-original-src="${HOST}/logo.png?a=1&amp;b=2"`);
  expect(body).not.toMatch(/\ssrc=/);
});

/** The frame's document as the core writes it (`message::quote_document`). */
const frame = (body: string, images: string) =>
  `<!doctype html><html><head><meta charset="utf-8"><meta name="referrer" content="no-referrer">` +
  `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${images}; style-src 'unsafe-inline'"></head><body>${body}</body></html>`;
const background = `<p style="background-image:url(${HOST}/bg.png)">Winter offers</p>`;

test("a complex original's frame loads nothing while blocked, and Edit original gives boxes", async ({ page }) => {
  const asked = await watchHost(page);
  await forward(page, {
    bodyHtml: HEADER,
    quote: frame(`${background}<img alt="Pallet" src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='132' height='34'/%3E">`, "data:"),
    quoteEditable: `<p>Winter offers</p>${LOGO}`,
    showRemotePictures: false,
  });
  const quote = page.frameLocator("iframe.quote");
  await expect(quote.getByText("Winter offers")).toBeVisible();
  await expect.poll(() => quote.locator("img").evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(132);
  await page.getByRole("button", { name: "Edit original" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Edit original" }).click();
  await expect(page.locator(".ProseMirror .nm-picture-blocked")).toHaveCount(1);
  await expect.poll(async () => (await saves(page)).at(-1)?.dropQuote).toBe(true);
  expect((await saves(page)).at(-1)!.bodyHtml).toContain("logo.png");
  expect(asked).toEqual([]);
});

test("a complex original's frame loads allowed pictures without a Referer", async ({ page }) => {
  const asked = await watchHost(page);
  await forward(page, {
    bodyHtml: HEADER,
    quote: frame(`${background}<img src="${HOST}/a.png">`, "data: https:"),
    quoteEditable: LOGO,
    showRemotePictures: true,
  });
  await expect.poll(() => asked.map((a) => a.url).sort()).toEqual([`${HOST}/a.png`, `${HOST}/bg.png`]);
  expect(asked.every((a) => a.referer === undefined)).toBe(true);
});
