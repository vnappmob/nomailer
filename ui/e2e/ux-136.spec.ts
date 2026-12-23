/**
 * Card ux-136: a picture wider than the reading pane is shown at the pane's
 * width with its proportions, so a message with a photo is read without
 * scrolling sideways. The bodies are opened through the stub, whose frame
 * style is a copy of the core's. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

const picture = (width: number, height: number) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}"><rect width="100%" height="100%" fill="teal"/></svg>`)}`;
const PHOTO = picture(3000, 1500);

async function open(page: Page, body: string, width = 1280) {
  await page.setViewportSize({ width, height: 800 });
  await page.addInitScript((b) => {
    window.__nomailerStubBody = b;
  }, body);
  await page.goto("/");
  await page.locator("button.row").first().click();
  const frame = page.locator("article.reader iframe.body");
  await expect(frame).toBeVisible();
  await expect.poll(() => frame.evaluate((f) => (f as HTMLIFrameElement).contentDocument?.readyState)).toBe("complete");
  return frame;
}

type Frame = Awaited<ReturnType<typeof open>>;

/** The document's width and overflow, and each picture's box. */
const look = (frame: Frame) =>
  frame.evaluate((f) => {
    const doc = (f as HTMLIFrameElement).contentDocument!;
    const root = doc.documentElement;
    return {
      client: root.clientWidth,
      over: root.scrollWidth - root.clientWidth,
      cut: root.offsetHeight - f.clientHeight,
      pictures: [...doc.images].map((i) => ({ w: i.getBoundingClientRect().width, h: i.getBoundingClientRect().height })),
    };
  });

const wide: Record<string, string> = {
  "a photo without a stated size": `<p>Hi</p><img src="${PHOTO}">`,
  "a photo with width and height attributes": `<p>Hi</p><img width="3000" height="1500" src="${PHOTO}">`,
  "a photo sized by its style": `<p><img style="width:3000px;height:1500px" src="${PHOTO}"></p>`,
  "a photo in a layout table": `<table><tr><td>Hi<br><img width="3000" height="1500" src="${PHOTO}"></td></tr></table>`,
  "a linked photo in a padded block": `<div style="padding:0 40px"><a href="https://example.test/"><img width="3000" height="1500" src="${PHOTO}"></a></div>`,
  "a photo in a message with its own margins": `<style>body{margin:0;padding:10px}</style><img width="3000" height="1500" src="${PHOTO}">`,
};

for (const width of [1280, 900]) {
  for (const [name, body] of Object.entries(wide)) {
    test(`${name} fits the pane at ${width} px and keeps its proportions`, async ({ page }) => {
      const frame = await open(page, body, width);
      await expect.poll(async () => (await look(frame)).over).toBeLessThanOrEqual(0);
      const seen = await look(frame);
      const [p] = seen.pictures;
      expect(p!.w, JSON.stringify(seen)).toBeGreaterThan(seen.client * 0.7);
      expect(Math.abs(p!.w / p!.h - 2), JSON.stringify(seen)).toBeLessThan(0.05);
      await expect.poll(async () => (await look(frame)).cut).toBeLessThanOrEqual(0);
    });
  }
}

test("a photo follows the pane when the window is resized", async ({ page }) => {
  // Two widths of the same layout: at 900 px the window drops a pane, so its reader is wider.
  const frame = await open(page, `<img width="3000" height="1500" src="${PHOTO}">`, 1280);
  const fills = async () => {
    const { client, over, pictures } = await look(frame);
    // The frame style's margin is 28 px on each side.
    return { client, over, off: Math.abs(pictures[0]!.w - (client - 56)) <= 1.5 ? 0 : pictures[0]!.w };
  };
  const narrow = await fills();
  expect(narrow).toMatchObject({ over: 0, off: 0 });
  await page.setViewportSize({ width: 1700, height: 800 });
  await expect.poll(async () => (await fills()).client).toBeGreaterThan(narrow.client + 100);
  await expect.poll(fills).toMatchObject({ over: 0, off: 0 });
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect.poll(fills).toEqual(narrow);
});

test("a photo fits with the text zoomed", async ({ page }) => {
  await page.addInitScript(() => {
    window.localStorage.setItem("textZoom", "150");
  });
  const frame = await open(page, `<p>Hi</p><img width="3000" height="1500" src="${PHOTO}">`);
  const zoom = await frame.evaluate((f) => getComputedStyle((f as HTMLIFrameElement).contentDocument!.documentElement).zoom);
  expect(zoom).toBe("1.5");
  await expect.poll(async () => (await look(frame)).over).toBeLessThanOrEqual(1);
  const { client, pictures } = await look(frame);
  expect(pictures[0]!.w).toBeGreaterThan(0);
  expect(Math.abs(pictures[0]!.w / pictures[0]!.h - 2), `${client}`).toBeLessThan(0.05);
});

test("pictures that fit keep the size the message states", async ({ page }) => {
  const small = picture(200, 100);
  const frame = await open(
    page,
    `<img src="${small}"><img width="120" height="90" src="${small}"><img width="300" height="4" src="${picture(1, 1)}">` +
      `<table width="400"><tr><td><img src="${small}"></td><td>${"A long text beside the picture. ".repeat(20)}</td></tr></table>`,
  );
  expect((await look(frame)).pictures).toEqual([{ w: 200, h: 100 }, { w: 120, h: 90 }, { w: 300, h: 4 }, { w: 200, h: 100 }]);
});

test("a newsletter of fixed width keeps its picture and scrolls as before", async ({ page }) => {
  const frame = await open(page, `<table width="1400"><tr><td><img width="1400" height="100" src="${picture(1400, 100)}"></td></tr></table>`, 900);
  const { over, pictures } = await look(frame);
  expect(over).toBeGreaterThan(0);
  expect(pictures[0]).toEqual({ w: 1400, h: 100 });
});
