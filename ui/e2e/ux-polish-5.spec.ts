/**
 * Card ux-08: the fifth UX polish pass, checked in WebKit against the stub
 * bridge. G6 and U10: the design system's date and time fields replace the
 * native inputs; G7: the "Mail server found" table. G8 (the quote's margin)
 * is checked through the stub's copy of the core's quote style.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

test.use({ locale: "en-GB" });

async function argsOf(page: Page, method: string): Promise<unknown[][]> {
  return page.evaluate(
    (m) => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m).map((c) => c.args),
    method,
  );
}

async function newEvent(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /New event/ }).first().click();
  return page.getByRole("dialog", { name: "New event" });
}

const focusedLabel = (page: Page) => page.evaluate(() => document.activeElement?.getAttribute("aria-label") ?? "");

test("G6: no native date or time input is left in the event editor", async ({ page }) => {
  const dialog = await newEvent(page);
  await expect(dialog.locator('input[type="date"], input[type="time"], input[type="datetime-local"]')).toHaveCount(0);
  const start = dialog.getByRole("combobox", { name: "Start date" });
  await expect(start).toBeVisible();
  // Shown in the locale's words, with the weekday.
  await expect(start).toHaveValue(/^[A-Z][a-z]{2},? \d{1,2} [A-Z][a-z]{2} \d{4}$/);
  await expect(dialog.getByRole("combobox", { name: "Start time" })).toHaveValue(/^\d{2}:\d{2}$/);
});

test("U10: each date and time field is one Tab stop with a focus ring", async ({ page }) => {
  const dialog = await newEvent(page);
  const start = dialog.getByRole("combobox", { name: "Start date" });
  await start.focus();
  const ring = await start.evaluate((el) => getComputedStyle(el).outlineStyle);
  expect(ring).not.toBe("none");
  await page.keyboard.press("Tab");
  expect(await focusedLabel(page)).toBe("Start time");
  await page.keyboard.press("Tab");
  expect(await focusedLabel(page)).toBe("End date");
  await page.keyboard.press("Tab");
  expect(await focusedLabel(page)).toBe("End time");
});

test("G6: a typed date is read, and the end moves with the start", async ({ page }) => {
  // A new event starts at the next half hour; after 23:30 its end is on the
  // next day, so the clock is fixed at midday here (late-evening.spec.ts covers midnight).
  await page.clock.install({ time: new Date("2026-11-24T12:10:00") });
  const dialog = await newEvent(page);
  const start = dialog.getByRole("combobox", { name: "Start date" });
  const end = dialog.getByRole("combobox", { name: "End date" });
  await start.fill("30/11/2026");
  await start.press("Tab");
  await expect(start).toHaveValue(/30 Nov 2026/);
  await expect(start).not.toHaveAttribute("aria-invalid", "true");
  await expect(end).toHaveValue(/30 Nov 2026/);
  // ISO and month names work too; Up and Down move a day.
  await start.fill("2026-12-03");
  await start.press("Tab");
  await start.focus();
  await expect(start).toHaveValue(/3 Dec 2026/);
  await start.press("ArrowDown");
  await expect(start).toHaveValue(/4 Dec 2026/);
  await start.press("ArrowUp");
  await start.press("ArrowUp");
  await expect(start).toHaveValue(/2 Dec 2026/);
});

test("G6: text that is not a date marks the field and blocks saving", async ({ page }) => {
  const dialog = await newEvent(page);
  await dialog.getByRole("textbox", { name: /Title/ }).first().fill("Synthetic event");
  const start = dialog.getByRole("combobox", { name: "Start date" });
  await start.fill("31/11/2026");
  await start.press("Tab");
  await expect(start).toHaveAttribute("aria-invalid", "true");
  expect(await start.evaluate((el: HTMLInputElement) => el.validationMessage)).toMatch(/Type a date such as 30\/11\/2026/);
  await dialog.getByRole("button", { name: /^Save/ }).first().click();
  await page.waitForTimeout(100);
  expect(await calls(page)).not.toContain("calendar.createEvent");
  await start.fill("1 Dec 2026");
  await start.press("Tab");
  await expect(start).not.toHaveAttribute("aria-invalid", "true");
  await dialog.getByRole("button", { name: /^Save/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect((create?.[2] as { start: string }).start).toMatch(/^2026-12-01T/);
});

test("G6: the mini month opens from the keyboard, moves by arrow keys and picks a day", async ({ page }) => {
  const dialog = await newEvent(page);
  const start = dialog.getByRole("combobox", { name: "Start date" });
  await start.fill("30/11/2026");
  await start.press("Tab");
  await start.focus();
  await start.press("Alt+ArrowDown");
  const pop = page.getByRole("dialog", { name: "Start date" });
  await expect(pop).toBeVisible();
  await expect(start).toHaveAttribute("aria-expanded", "true");
  // The focus starts on the chosen day, which is marked pressed.
  const day = () => page.evaluate(() => document.activeElement?.getAttribute("aria-label") ?? "");
  expect(await day()).toMatch(/Monday,? 30 November/);
  expect(await page.evaluate(() => document.activeElement?.getAttribute("aria-pressed"))).toBe("true");
  // Moving past the grid turns the month.
  await page.keyboard.press("ArrowDown");
  expect(await day()).toMatch(/Monday,? 7 December/);
  await expect(pop.getByText("December 2026", { exact: true })).toBeVisible();
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Enter");
  await expect(pop).toHaveCount(0);
  await expect(start).toBeFocused();
  await expect(start).toHaveValue(/6 Dec 2026/);
  // Escape closes without a change, and leaves the editor open.
  await start.press("Alt+ArrowDown");
  await expect(pop).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Escape");
  await expect(pop).toHaveCount(0);
  await expect(dialog).toBeVisible();
  await expect(start).toBeFocused();
  await expect(start).toHaveValue(/6 Dec 2026/);
});

test("G6: the mini month opens on a click and closes on a click outside", async ({ page }) => {
  const dialog = await newEvent(page);
  await dialog.getByRole("button", { name: "Choose start date" }).click();
  const pop = page.getByRole("dialog", { name: "Start date" });
  await expect(pop).toBeVisible();
  const box = (await pop.boundingBox())!;
  const field = (await dialog.getByRole("combobox", { name: "Start date" }).boundingBox())!;
  expect(box.y).toBeGreaterThan(field.y);
  await dialog.getByRole("textbox", { name: /Title/ }).first().click();
  await expect(pop).toHaveCount(0);
});

test("G6: the time field suggests every 15 minutes and reads typed times", async ({ page }) => {
  const dialog = await newEvent(page);
  const time = dialog.getByRole("combobox", { name: "Start time" });
  await time.fill("8:30");
  await time.press("Tab");
  await expect(time).toHaveValue("08:30");
  await time.focus();
  await time.press("ArrowDown");
  const list = page.getByRole("listbox", { name: "Start time" });
  await expect(list).toBeVisible();
  await expect(list.getByRole("option")).toHaveCount(96);
  await expect(list.getByRole("option", { name: "08:30" })).toHaveAttribute("aria-selected", "true");
  // The active option follows the arrow keys through aria-activedescendant.
  await time.press("ArrowDown");
  const active = await time.getAttribute("aria-activedescendant");
  expect(await page.locator(`[id="${active}"]`).textContent()).toContain("08:45");
  await time.press("Enter");
  await expect(list).toHaveCount(0);
  await expect(time).toHaveValue("08:45");
  await time.fill("1410");
  await time.press("Tab");
  await expect(time).toHaveValue("14:10");
  await time.fill("25:00");
  await time.press("Tab");
  await expect(time).toHaveAttribute("aria-invalid", "true");
  await time.focus();
  await time.press("ArrowDown");
  await expect(list).toBeVisible();
  await time.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(dialog).toBeVisible();
});

test("G6: repeat until uses the date field with the start as its minimum", async ({ page }) => {
  const dialog = await newEvent(page);
  await dialog.getByRole("combobox", { name: "Start date" }).fill("30/11/2026");
  await dialog.getByRole("combobox", { name: "Start date" }).press("Tab");
  await dialog.getByLabel("Repeat", { exact: true }).selectOption("weekly");
  await dialog.getByLabel("Repeat ends").selectOption("until");
  const last = dialog.getByRole("combobox", { name: "Last day" });
  await last.fill("1/11/2026");
  await last.press("Tab");
  await expect(last).toHaveAttribute("aria-invalid", "true");
  await last.fill("31/12/2026");
  await last.press("Tab");
  await expect(last).not.toHaveAttribute("aria-invalid", "true");
  await expect(last).toHaveValue(/31 Dec 2026/);
});

test("G6: automatic replies use date and time fields", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: "Automatic replies" }).first().click();
  await page.getByRole("button", { name: "Change…" }).click();
  await expect(page.locator('input[type="datetime-local"]')).toHaveCount(0);
  await page.getByText("Send automatic replies", { exact: true }).click();
  await page.getByText("Send replies only during this time period").click();
  const date = page.getByRole("combobox", { name: "Start date" });
  await expect(date).toBeEnabled();
  await expect(date).toHaveValue(/\d{4}$/);
  await page.getByRole("combobox", { name: "End date" }).fill("31/12/2026");
  await page.getByRole("combobox", { name: "End date" }).press("Tab");
  await page.getByRole("combobox", { name: "End time" }).fill("17:00");
  await page.getByRole("combobox", { name: "End time" }).press("Tab");
  await page.getByLabel("Message").fill("Away until January.");
  await page.locator("form.dialog").getByRole("button", { name: "OK" }).click();
  await expect.poll(() => calls(page)).toContain("setAutoReplies");
  const [set] = await argsOf(page, "setAutoReplies");
  const until = (set?.[1] as { until: number | null }).until;
  expect(until).toBe(new Date(2026, 11, 31, 17, 0).getTime());
});

test("G7: the mail server found step shows Server, Found through and Connection", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      discoverServer: () => ({
        sessionUrl: "imaps://imap.example.test:993?smtp=smtp.example.test:587",
        host: "imap.example.test",
        via: "DNS SRV records of your email domain (IMAP and SMTP)",
        protocol: "imap",
        servers: [
          { role: "imap", host: "imap.example.test", port: 993, security: "tls" },
          { role: "smtp", host: "smtp.example.test", port: 587, security: "starttls" },
        ],
      }),
    };
  });
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByLabel("Email address").fill("someone@example.test");
  await page.getByLabel("Password").fill("synthetic");
  await page.getByRole("button", { name: "Continue" }).click();
  const found = page.getByRole("region", { name: "Server found for someone@example.test" });
  await expect(found).toBeVisible();
  await expect(found.getByText("We found imap.example.test")).toBeVisible();
  await expect(found.getByText(/IMAP \+ SMTP server for someone@example.test/)).toBeVisible();
  const rows = await found.locator("dt").allTextContents();
  expect(rows).toEqual(["Server", "Found through", "Connection"]);
  await expect(found.getByText("Incoming (IMAP): imap.example.test:993")).toBeVisible();
  await expect(found.getByText("Outgoing (SMTP): smtp.example.test:587")).toBeVisible();
  await expect(found.getByText("Encrypted: TLS (IMAP), STARTTLS (SMTP)")).toBeVisible();
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect.poll(() => calls(page)).toContain("addAccount");
});

test("G8: the composer's quote frame has the smaller margin", async ({ page }) => {
  // Since ux-91 (D89) only a complex original keeps the frame: the reply is one the core judged
  // complex, its quote wrapped by the stub's mirror of the core's `quote_document`.
  await page.goto("/");
  await page.evaluate(async () => {
    const stubPath = "/src/bridge/stub.ts";
    const { quoteDocument } = (await import(/* @vite-ignore */ stubPath)) as { quoteDocument: (body: string) => string };
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      createReply: {
        id: 300,
        accountId: 1,
        identityId: 1,
        to: "news@example.test",
        cc: "",
        bcc: "",
        subject: "Re: December offers",
        bodyHtml: "<hr><p><strong>From:</strong> News &lt;news@example.test&gt;<br><strong>Subject:</strong> December offers</p>",
        quote: quoteDocument('<table><tr><td bgcolor="#1e3a5f">Winter pallet sizes</td></tr></table>'),
        quoteEditable: "<table><tbody><tr><td>Winter pallet sizes</td></tr></tbody></table>",
        isReply: true,
        sending: false,
      },
    };
  });
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: /^Reply$/ }).first().click();
  const frame = page.frameLocator('iframe[title="Original message"]');
  const margin = await frame.locator("body").evaluate((el) => getComputedStyle(el).margin);
  expect(margin).toBe("12px 16px");
  const overscroll = await frame
    .locator("html")
    .evaluate((el) => getComputedStyle(el).getPropertyValue("overscroll-behavior") || "auto");
  expect(overscroll).toBe("auto");
});
