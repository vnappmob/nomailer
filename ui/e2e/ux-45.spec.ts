/**
 * Card ux-45 (D52): remote images. The stub bridge plays the shell's part as
 * the shell decides it (policy, per-message choice, trusted senders and
 * domains, Junk), keeping its state in `sessionStorage` so that a test can
 * change it as the Settings window would. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

interface Recorded {
  method: string;
  args: unknown[];
}

const calls = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

interface ShellOptions {
  policy?: string;
  /** Once images are allowed, one style reference stays removed. */
  partial?: boolean;
  sender?: string;
  junk?: boolean;
  /** Trackers the core removed (card ux-60, D64), in every image state. */
  trackers?: number;
  /** Other remote references while blocked (default 2). */
  blocked?: number;
}

/** The stub's `loadMessage` and trust calls as the shell answers them; each message has two remote images. */
async function stubShell(page: Page, opts: ShellOptions = {}) {
  await page.addInitScript((o: ShellOptions) => {
    const get = (k: string, d: string) => sessionStorage.getItem(k) ?? d;
    const list = (k: string): string[] => JSON.parse(get(k, "[]")) as string[];
    const add = (k: string, v: string) => {
      if (!list(k).includes(v)) sessionStorage.setItem(k, JSON.stringify([...list(k), v]));
    };
    if (sessionStorage.getItem("ux45-policy") === null) sessionStorage.setItem("ux45-policy", o.policy ?? "ask");
    const sender = o.sender ?? "news@shop.example.test";
    const domain = sender.split("@")[1] ?? "";
    const publicDomain = domain === "gmail.com";
    window.__nomailerStubOverrides = {
      allowImagesFrom: (email: unknown) => add("ux45-senders", String(email)),
      allowImagesFromDomain: (d: unknown) => add("ux45-domains", String(d)),
      loadMessage: (id: unknown, showImages: unknown) => {
        const email = Number(id);
        const policy = get("ux45-policy", "ask");
        if (showImages === true && policy === "ask") add("ux45-shown", String(email));
        const trusted = list("ux45-senders").includes(sender) || list("ux45-domains").includes(domain);
        const allowed =
          !o.junk && (policy === "always" || (policy === "ask" && (trusted || list("ux45-shown").includes(String(email)))));
        return {
          subject: `Newsletter ${email}`,
          from: [{ name: "News Example", email: sender }],
          to: [{ name: null, email: "pilot@example.test" }],
          cc: [],
          date: Math.floor(Date.now() / 1000),
          text: null,
          html: `<!doctype html><html><body><p class="marker">${allowed ? "with images" : "blocked"}</p></body></html>`,
          blockedRemote: allowed ? (o.partial ? 1 : 0) : (o.blocked ?? 2),
          trackersBlocked: o.trackers ?? 0,
          trackerHosts: o.trackers ? ["open.example.test", "t.example.test"] : [],
          trackerHostTotal: o.trackers ? 2 : 0,
          remotePolicy: policy,
          images: o.junk ? "junk" : allowed ? "allowed" : "blocked",
          trust: true,
          trustDomain: publicDomain ? null : domain,
          attachments: [],
        };
      },
    };
  }, opts);
}

const notice = (page: Page) => page.locator("p.notice.blocked");
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const marker = (page: Page) => page.frameLocator("iframe").first().locator(".marker");

async function openFirst(page: Page) {
  await page.goto("/");
  await page.locator("button.row", { hasText: "Quarterly planning notes" }).click();
  await expect(marker(page)).toBeVisible();
}

test("by default the notice offers this message, the sender, the domain and the settings", async ({ page }) => {
  await stubShell(page);
  await openFirst(page);
  await expect(notice(page)).toContainText("blocked 2 remote images or styles");
  for (const name of ["Show images", "Always from news@shop.example.test", "Always from @shop.example.test", "Privacy settings…"]) {
    await expect(button(page, name)).toBeVisible();
  }
  await button(page, "Privacy settings…").click();
  await expect.poll(() => calls(page, "openSettings")).toContainEqual(["privacy"]);
});

test("Show images loads this message only", async ({ page }) => {
  await stubShell(page);
  await openFirst(page);
  await button(page, "Show images").click();
  await expect(marker(page)).toHaveText("with images");
  await expect(notice(page)).toHaveCount(0);
  expect((await calls(page, "loadMessage")).filter((a) => a[1] === true)).toHaveLength(1);
  expect(await calls(page, "allowImagesFrom")).toHaveLength(0);
});

test("Always from the domain trusts the domain and loads the message", async ({ page }) => {
  await stubShell(page);
  await openFirst(page);
  await button(page, "Always from @shop.example.test").click();
  await expect(marker(page)).toHaveText("with images");
  expect(await calls(page, "allowImagesFromDomain")).toEqual([["shop.example.test"]]);
  // Trusting is not a per-message choice.
  expect((await calls(page, "loadMessage")).filter((a) => a[1] === true)).toHaveLength(0);
});

test("a public mail provider gets no domain choice", async ({ page }) => {
  await stubShell(page, { sender: "someone@gmail.com" });
  await openFirst(page);
  await expect(button(page, "Always from someone@gmail.com")).toBeVisible();
  await expect(page.getByRole("button", { name: /^Always from @/ })).toHaveCount(0);
});

test("Junk explains and offers no choice", async ({ page }) => {
  await stubShell(page, { junk: true });
  await openFirst(page);
  await expect(notice(page)).toContainText("never loaded in Junk Email");
  await expect(notice(page).getByRole("button")).toHaveCount(0);
});

test("a privacy change in Settings applies to the open message at once", async ({ page }) => {
  await stubShell(page, { policy: "block" });
  await openFirst(page);
  // Under "Never load" the notice offers only the settings.
  await expect(button(page, "Privacy settings…")).toBeVisible();
  await expect(button(page, "Show images")).toHaveCount(0);

  await page.evaluate(() => {
    sessionStorage.setItem("ux45-policy", "ask");
    window.__nomailerStub?.emit("onSettingsChanged", "privacy");
  });
  await expect(button(page, "Show images")).toBeVisible();

  await page.evaluate(() => {
    sessionStorage.setItem("ux45-policy", "always");
    window.__nomailerStub?.emit("onSettingsChanged", "privacy");
  });
  await expect(marker(page)).toHaveText("with images");
  await expect(notice(page)).toHaveCount(0);
  expect((await calls(page, "loadMessage")).filter((a) => a[1] === true)).toHaveLength(0);
});

test("a privacy change in Settings applies to an open conversation at once", async ({ page }) => {
  await stubShell(page, { policy: "block" });
  await page.addInitScript(() => {
    window.__nomailerStubConversation = { size: 2 };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  const frames = page.locator(".thread iframe.body");
  await expect(frames).toHaveCount(2);
  for (const i of [0, 1]) await expect(frames.nth(i).contentFrame().locator(".marker")).toHaveText("blocked");

  await page.evaluate(() => {
    sessionStorage.setItem("ux45-policy", "always");
    window.__nomailerStub?.emit("onSettingsChanged", "privacy");
  });
  for (const i of [0, 1]) await expect(frames.nth(i).contentFrame().locator(".marker")).toHaveText("with images");
  await expect(page.locator(".thread .notice")).toHaveCount(0);
});

test("a conversation offers the choices per message; trusting the sender loads every message", async ({ page }) => {
  await stubShell(page);
  await page.addInitScript(() => {
    window.__nomailerStubConversation = { size: 2 };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  const frames = page.locator(".thread iframe.body");
  await expect(frames).toHaveCount(2);
  const thread = page.locator(".thread");
  await expect(thread.getByRole("button", { name: "Show images", exact: true })).toHaveCount(2);

  // Show images on one message loads that one only.
  await thread.getByRole("button", { name: "Show images", exact: true }).first().click();
  await expect(frames.nth(0).contentFrame().locator(".marker")).toHaveText("with images");
  await expect(frames.nth(1).contentFrame().locator(".marker")).toHaveText("blocked");

  // Always from the sender loads the other as well.
  await thread.getByRole("button", { name: "Always from news@shop.example.test", exact: true }).click();
  await expect(frames.nth(1).contentFrame().locator(".marker")).toHaveText("with images");
  await expect(thread.locator(".notice")).toHaveCount(0);
});

test("after Show images, references no policy can load leave one line without a button", async ({ page }) => {
  await stubShell(page, { partial: true });
  await openFirst(page);
  await button(page, "Show images").click();
  await expect(marker(page)).toHaveText("with images");
  await expect(notice(page)).toHaveCount(0);
  await expect(button(page, "Show images")).toHaveCount(0);
  await expect(page.locator("p.partial")).toBeVisible();
});

test("the message window has the same notice", async ({ page }) => {
  await stubShell(page);
  await page.goto("/?window=message&email=1");
  await expect(notice(page)).toBeVisible();
  await expect(button(page, "Always from @shop.example.test")).toBeVisible();
  await button(page, "Show images").click();
  await expect(marker(page)).toHaveText("with images");
  await expect(notice(page)).toHaveCount(0);
});

// Card ux-60 (D64): trackers stay blocked after Show images, and the line says so.
const trackersLine = (page: Page) => page.locator(".trackers");

test("the trackers line lists the hosts and stays after Show images", async ({ page }) => {
  await stubShell(page, { trackers: 3 });
  await openFirst(page);
  await expect(trackersLine(page)).toContainText("3 trackers blocked");
  await expect(page.locator(".trackers .hosts")).toHaveCount(0);
  const toggle = page.getByRole("button", { name: "Show the blocked trackers" });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect(page.getByRole("button", { name: "Hide the blocked trackers" })).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".trackers .hosts li")).toHaveText(["open.example.test", "t.example.test"]);
  await button(page, "Show images").click();
  await expect(marker(page)).toHaveText("with images");
  await expect(notice(page)).toHaveCount(0);
  await expect(trackersLine(page)).toContainText("3 trackers blocked");
});

test("a message with only trackers shows the line without Show images", async ({ page }) => {
  await stubShell(page, { trackers: 1, blocked: 0 });
  await openFirst(page);
  await expect(trackersLine(page)).toContainText("1 tracker blocked");
  await expect(notice(page)).toHaveCount(0);
  await expect(button(page, "Show images")).toHaveCount(0);
});
