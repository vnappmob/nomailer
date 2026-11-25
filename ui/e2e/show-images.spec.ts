/**
 * "Show images" is remembered per message: once pressed, the message opens
 * with its remote images, also after selecting another message and after a
 * reload of the app. The stub bridge plays the shell's part as the shell
 * does it (`load_message` remembers `showImages` in the store and answers
 * later opens with the images allowed); it keeps that in `sessionStorage`
 * so it survives the reload. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

interface Recorded {
  method: string;
  args: unknown[];
}

const loads = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "loadMessage").map((c) => c.args),
  );

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const KEY = "e2e-images-shown";
    const shown = (): number[] => JSON.parse(sessionStorage.getItem(KEY) ?? "[]") as number[];
    window.__nomailerStubOverrides = {
      loadMessage: (id: unknown, showImages: unknown) => {
        const email = Number(id);
        if (showImages === true && !shown().includes(email)) {
          sessionStorage.setItem(KEY, JSON.stringify([...shown(), email]));
        }
        const images = shown().includes(email);
        return {
          subject: `Newsletter ${email}`,
          from: [{ name: "News Example", email: "news@example.test" }],
          to: [{ name: null, email: "pilot@example.test" }],
          cc: [],
          date: Math.floor(Date.now() / 1000),
          text: null,
          html: `<!doctype html><html><body><p class="marker">${images ? "with images" : "blocked"}</p></body></html>`,
          blockedRemote: images ? 0 : 2,
          remotePolicy: "ask",
          attachments: [],
        };
      },
    };
  });
});

const notice = (page: Page) => page.locator("p.notice.blocked");
const body = (page: Page) => page.frameLocator("iframe").first().locator(".marker");

test("Show images stays in effect when the message is opened again", async ({ page }) => {
  await page.goto("/");
  const first = page.locator("button.row", { hasText: "Quarterly planning notes" });
  const second = page.locator("button.row", { hasText: "Lunch on Friday" });
  await first.click();
  await expect(notice(page)).toBeVisible();
  await expect(body(page)).toHaveText("blocked");

  await page.getByRole("button", { name: "Show images", exact: true }).click();
  await expect(notice(page)).toHaveCount(0);
  await expect(body(page)).toHaveText("with images");

  // Another message is still asked about.
  await second.click();
  await expect(notice(page)).toBeVisible();

  // The first opens with its images and without the notice.
  await first.click();
  await expect(body(page)).toHaveText("with images");
  await expect(notice(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Show images", exact: true })).toHaveCount(0);
  // The reader asked for the images once; every other open is a plain one.
  expect((await loads(page)).filter((a) => a[1] === true)).toHaveLength(1);

  // And again after the app is reloaded.
  await page.reload();
  await first.click();
  await expect(body(page)).toHaveText("with images");
  await expect(notice(page)).toHaveCount(0);
  expect((await loads(page)).filter((a) => a[1] === true)).toHaveLength(0);
});
