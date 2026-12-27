import { expect, test } from "@playwright/test";

/**
 * The budget of the pictures of an Office file (card ux-142, D120), on the function the packages
 * decode them with. The pictures are drawn here.
 */
declare global {
  interface Window {
    kept: HTMLCanvasElement[];
  }
}

test.beforeEach(async ({ page }) => {
  await page.goto("/office.html?file=q4-vendor-review.pptx");
  await expect(page.getByRole("contentinfo")).toContainText("Slide 1");
  await page.evaluate(() => {
    window.kept = [];
    Object.assign(window, {
      async picture(width: number, height: number) {
        const canvas = document.createElement("canvas");
        // The packages read `width` of the pictures they are given only.
        canvas.width = width;
        canvas.height = height;
        const to = canvas.getContext("2d")!;
        to.fillStyle = "#0a0";
        to.fillRect(0, 0, width, height);
        const data = await new Promise<Blob | null>((done) => canvas.toBlob(done));
        canvas.width = 0;
        return data!;
      },
      /** What a picture holds, without drawing it. */
      px(canvas: HTMLCanvasElement) {
        const of = (side: "width" | "height") => Object.getOwnPropertyDescriptor(HTMLCanvasElement.prototype, side)!.get!.call(canvas) as number;
        return of("width") * of("height");
      },
      /** Says it is this large and holds nothing. */
      claim(width: number, height: number) {
        const v = new DataView(new ArrayBuffer(60));
        [0x89504e47, 0x0d0a1a0a, 13, 0x49484452, width, height].forEach((n, i) => v.setUint32(i * 4, n));
        return new Blob([v]);
      },
    });
  });
});

type Tools = { picture(w: number, h: number): Promise<Blob>; px(c: HTMLCanvasElement): number; claim(w: number, h: number): Blob };

test("a picture that says it is too large is refused, and an ordinary one is drawn", async ({ page }) => {
  const seen = await page.evaluate(async () => {
    const { picture, claim, px } = window as unknown as Tools;
    const refused = (data: Blob) => createImageBitmap(data).then(
      () => "",
      (e: Error) => e.message,
    );
    const drawn = (await createImageBitmap(await picture(300, 200))) as unknown as HTMLCanvasElement;
    const green = drawn.getContext("2d")!.getImageData(150, 100, 1, 1).data[1];
    return { large: await refused(claim(30_000, 30_000)), unknown: await refused(new Blob(["<svg/>".padEnd(60)])), px: px(drawn), green };
  });
  expect(seen).toEqual({ large: "the picture is not drawn", unknown: "the picture is not drawn", px: 60_000, green: 170 });
});

test("many photos stay within the budget, and one comes back when it is drawn again", async ({ page }) => {
  test.setTimeout(60_000);
  const seen = await page.evaluate(async () => {
    const { picture, px } = window as unknown as Tools;
    const photo = await picture(3000, 2000);
    const all = () => window.kept.reduce((sum, c) => sum + px(c), 0);
    const next = async () => window.kept.push((await createImageBitmap(photo)) as unknown as HTMLCanvasElement);
    // On one page: all of them show, smaller as there are more.
    for (let i = 0; i < 14; i++) await next();
    const page1 = { all: all(), least: Math.min(...window.kept.map(px)) };
    await new Promise((done) => setTimeout(done, 2100));
    // On the pages after it: the first ones make room, and these are whole.
    for (let i = 0; i < 6; i++) await next();
    const page2 = { all: all(), first: px(window.kept[0]), last: px(window.kept[19]) };
    await new Promise((done) => setTimeout(done, 2100));
    void window.kept[0].width;
    for (let i = 0; i < 100 && px(window.kept[0]) < 1_000_000; i++) await new Promise((done) => setTimeout(done, 50));
    const back = { all: all(), first: px(window.kept[0]) };
    for (const c of window.kept) (c as unknown as ImageBitmap).close();
    return { page1, page2, back, closed: all() };
  });
  const budget = 64_000_000;
  expect(seen.page1.all).toBeLessThanOrEqual(budget);
  expect(seen.page1.least).toBeGreaterThan(300_000);
  expect(seen.page2.all).toBeLessThanOrEqual(budget);
  expect(seen.page2.first).toBeLessThan(70_000);
  expect(seen.page2.last).toBeGreaterThan(5_900_000);
  expect(seen.back.all).toBeLessThanOrEqual(budget);
  expect(seen.back.first).toBeGreaterThan(5_900_000);
  expect(seen.closed).toBe(0);
});

test("the page loads no picture from the network", async ({ page }) => {
  await page.route("https://harbor.example/**", (route) => route.fulfill({ contentType: "image/svg+xml", body: "<svg xmlns='http://www.w3.org/2000/svg'/>" }));
  const loads = (src: string) =>
    page.evaluate(
      (address) =>
        new Promise<boolean>((done) => {
          const img = new Image();
          img.onload = () => done(true);
          img.onerror = () => done(false);
          img.src = address;
        }),
      src,
    );
  expect(await loads("https://harbor.example/a.svg")).toBe(false);
  expect(await loads("/favicon.svg")).toBe(true);
});
