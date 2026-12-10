/**
 * Card ux-03: the third UX polish pass, checked in WebKit against the stub
 * bridge. G1, G2 and G5 are the follow-ups of the ux-02 audit; K items come
 * from this pass's keyboard audit.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, noAutoOpen } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

/** The accessible name, or text, of the focused element. */
function focused(page: Page): Promise<string> {
  return page.evaluate(() => {
    const e = document.activeElement;
    if (!e || e === document.body) return "BODY";
    return (e.getAttribute("aria-label") ?? e.textContent ?? "").trim();
  });
}

test("G1: every select is drawn at the field height with its own chevron", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByText("Advanced").last().click();
  await page.getByText("IMAP and SMTP servers").click();
  const security = page.getByLabel("Security").first();
  const host = page.getByLabel("Host").first();
  await expect(security).toBeVisible();
  const [s, h] = await Promise.all([security.boundingBox(), host.boundingBox()]);
  expect(Math.round(s?.height ?? 0)).toBe(Math.round(h?.height ?? -1));
  const style = await security.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { appearance: cs.getPropertyValue("-webkit-appearance") || cs.appearance, image: cs.backgroundImage };
  });
  expect(style.appearance).toBe("none");
  expect(style.image).toContain("svg");
});

test("G1: the event editor's selects line up with its fields and stay keyboard-operable", async ({ page }) => {
  await openInbox(page);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /New event/ }).first().click();
  const repeat = page.getByLabel("Repeat", { exact: true });
  const location = page.getByLabel("Location");
  const [r, l] = await Promise.all([repeat.boundingBox(), location.boundingBox()]);
  expect(Math.round(r?.height ?? 0)).toBe(Math.round(l?.height ?? -1));
  // The calendar is a picker button since ux-89, not a select; it opens a listbox from the keyboard.
  const calendar = page.getByRole("button", { name: /^Calendar: / });
  await expect(calendar).toBeVisible();
  await calendar.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("listbox", { name: "Calendar" })).toBeVisible();
  await page.keyboard.press("Escape");
  for (const name of ["Time zone", "Repeat", "Reminder"]) {
    await expect(page.getByRole("combobox", { name, exact: true })).toBeVisible();
  }
  await repeat.selectOption("weekly");
  await expect(page.getByLabel("Repeat ends")).toBeVisible();
});

test("G1: the dark theme draws the chevron in its own colour", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("theme", "dark"));
  await page.goto("/?window=reminders");
  const image = await page.locator("select").first().evaluate((el) => getComputedStyle(el).backgroundImage);
  // --text-secondary of the dark theme, URL-encoded in the image.
  expect(image.toLowerCase()).toContain("b3c2bf");
});

const AUTH = "The server refused the username or password. Check them and try again.";

test("G2: a refused password shows a banner in the reading pane that opens the account's password field", async ({ page }) => {
  await page.addInitScript((text) => {
    window.__nomailerStubOverrides = {
      syncAccount: () => {
        // The shells reject with the kind (ux-05).
        throw { kind: "auth", message: text };
      },
    };
  }, AUTH);
  await openInbox(page);
  const banner = page.locator(".signin-banner");
  await expect(banner).toBeVisible();
  await expect(banner).toHaveAttribute("role", "alert");
  await expect(banner).toContainText("The server rejected the password for pilot@example.test.");
  await banner.getByRole("button", { name: "Update password…" }).click();
  const opened = await page.evaluate(() => window.__nomailerStub?.calls.filter((c) => c.method === "openSettings").map((c) => c.args[0]));
  expect(opened).toEqual(["password-1"]);
  // Still there with a message open.
  await page.locator("button.row").first().click();
  await expect(banner).toBeVisible();
  await expect(page.frameLocator("iframe.body").locator("body")).toContainText("The agenda for next week");
});

test("G2: other sync errors do not show the password banner", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      syncAccount: () => {
        throw { kind: "network", message: "Could not reach the server (timeout). Check the address and your connection." };
      },
    };
  });
  await openInbox(page);
  await expect(page.locator(".status")).toContainText("Could not reach the server");
  await expect(page.locator(".signin-banner")).toHaveCount(0);
});

test("G2: a refused change shows above the list, and Discard drops it through the queue", async ({ page }) => {
  await page.addInitScript(() => {
    let refused = [{ operationId: 11, action: "Move", subject: "Contract draft v3", error: "The server refused the change.", errorKind: "server" }];
    window.__nomailerStubOverrides = {
      listFailedChanges: () => refused,
      dismissChange: () => {
        refused = [];
      },
    };
  });
  await openInbox(page);
  const notice = page.locator("#unsaved-changes");
  await expect(notice).toContainText("1 change could not be saved:");
  await expect(notice).toContainText("Move: “Contract draft v3”. The server refused the change, so it was undone.");
  // Retry is offered too since ux-05; see ux-05.spec.ts.
  await expect(notice.getByRole("button", { name: "Retry" })).toHaveCount(1);
  // The folder pane points to it.
  await page.getByRole("button", { name: /Couldn't save/ }).click();
  await expect(notice).toBeFocused();
  await notice.getByRole("button", { name: "Discard" }).click();
  await expect(notice).toHaveCount(0);
  await expect(page.getByRole("button", { name: /Couldn't save/ })).toHaveCount(0);
  const dismissed = await page.evaluate(() => window.__nomailerStub?.calls.filter((c) => c.method === "dismissChange").map((c) => c.args));
  expect(dismissed).toEqual([[1, 11]]);
});

test("G2: a message that was not sent offers Retry and Discard from the list", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listOutbox: [{ draftId: 5, subject: "Budget", to: [], sending: true, failed: true, attempts: 3, error: "refused" }],
    };
  });
  await openInbox(page);
  const notice = page.locator("#unsaved-changes");
  await expect(notice).toContainText("“Budget” was not sent. It is kept in the Outbox.");
  await notice.getByRole("button", { name: "Retry" }).click();
  await expect.poll(async () => (await calls(page)).includes("retryDraft")).toBe(true);
  await notice.getByRole("button", { name: "Discard" }).click();
  await expect.poll(async () => (await calls(page)).includes("discardDraft")).toBe(true);
});

test("G5: the reply composer window is titled Re: and the original subject", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      loadDraft: {
        id: 100,
        accountId: 1,
        identityId: 1,
        to: "avery@example.test",
        cc: "",
        bcc: "",
        subject: "RE: Re: Quarterly planning notes",
        bodyHtml: "",
        quote: "<p>On Fri, Avery wrote:</p>",
        sending: false,
      },
    };
  });
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator("header.titlebar")).toHaveText("Re: Quarterly planning notes");
  await expect(page).toHaveTitle("Re: Quarterly planning notes");
  // Editing the subject does not change what the window answers.
  await page.getByLabel("Subject").fill("Something else");
  await expect(page.locator("header.titlebar")).toHaveText("Re: Quarterly planning notes");
});

test("G5: a new message window follows its subject", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await page.getByLabel("Subject").fill("Plan for Saturday");
  await expect(page.locator("header.titlebar")).toHaveText("Plan for Saturday");
});

test("K1: Tab reaches the title bar, the rail, the command bar and the reading pane", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await page.getByLabel("Search mail, calendar and contacts").focus();
  const stops: string[] = [];
  for (let i = 0; i < 9; i += 1) {
    await page.keyboard.press("Tab");
    stops.push(await focused(page));
  }
  expect(stops[0]).toMatch(/^v\d/); // the version, which opens Settings > About (card ux-66)
  expect(stops[1]).toMatch(/Mail$/);
  expect(stops[2]).toMatch(/^New message/);
  // Then the folder pane and the list, one stop each, past the splitters.
  await page.locator("button.row").first().focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  expect(await focused(page)).toBe("Avery Example"); // the sender, which opens the contact card
  await page.keyboard.press("Tab");
  expect(await focused(page)).toBe("Print"); // card p4-20: Print comes before the reply buttons
  await page.keyboard.press("Tab");
  expect(await focused(page)).toBe("Reply");
});

test("K2: the command bar and the rail are one tab stop each; the arrow keys move inside", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  const bar = page.getByRole("toolbar", { name: "Mail commands" });
  await bar.getByRole("button", { name: /New message/ }).focus();
  // The split arrow of New message (card ux-120), then Sync.
  await page.keyboard.press("ArrowRight");
  expect(await focused(page)).toBe("More new items");
  await page.keyboard.press("ArrowRight");
  expect(await focused(page)).toMatch(/^Sync/);
  await page.keyboard.press("ArrowRight");
  expect(await focused(page)).toMatch(/^Delete/);
  await page.keyboard.press("End");
  expect(await focused(page)).toMatch(/^More/);
  // The arrows did not open another message.
  await expect(page.locator("button.row.active")).toContainText("Avery Example");
  const tabbable = await bar.locator("button[tabindex='0']").count();
  expect(tabbable).toBe(1);

  const rail = page.getByRole("navigation", { name: "Modules" });
  await rail.getByRole("button", { name: /Mail/ }).focus();
  await page.keyboard.press("ArrowDown");
  expect(await focused(page)).toMatch(/Calendar$/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: /New event/ }).first()).toBeVisible();
  // The open module is the rail's stop.
  await expect(rail.locator("button[tabindex='0']")).toHaveText(/Calendar/);
});

test("K3: Settings is reachable by keyboard and its navigation is one tab stop", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByPlaceholder("Search settings").focus();
  await page.keyboard.press("Tab");
  expect(await focused(page)).toBe("Accounts");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "General" })).toBeVisible();
  await page.keyboard.press("Tab");
  // Into the page, not through every navigation item.
  expect(await page.evaluate(() => document.activeElement?.closest("main") !== null)).toBe(true);
});

test("K4: Escape returns the focus to what opened a menu or dialog", async ({ page }) => {
  await openInbox(page);
  await page.getByRole("button", { name: /More/ }).first().focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  expect(await focused(page)).toMatch(/^More/);

  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /New event/ }).first().focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await focused(page)).toMatch(/^New event/);
});

test("K5: Escape cancels removing, renaming and adding an account in Settings", async ({ page }) => {
  await page.goto("/?window=settings");
  // Since card ux-65 removing is a tab of the account's sheet: Escape closes the sheet; the focus returns to the row.
  await page.locator("[data-open-details]").first().focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: "Account details" })).toBeVisible();
  await page.getByRole("tab", { name: "Remove" }).click();
  await expect(page.getByRole("button", { name: "Remove Test account" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Account details" })).toHaveCount(0);
  await expect.poll(() => focused(page)).toMatch(/^Test account, .*Open account details/);

  // The sheet opens again on the tab last shown.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { name: "Remove" })).toHaveAttribute("aria-selected", "true");
  await page.getByRole("tab", { name: "General" }).click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Account details" })).toHaveCount(0);

  // A name typed in the sheet goes back with Escape; the next Escape closes the sheet.
  await page.keyboard.press("Enter");
  const name = page.getByLabel("Account name", { exact: true });
  await expect(name).toBeFocused();
  await name.fill("Another name");
  await page.keyboard.press("Escape");
  await expect(name).toHaveValue("Test account");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Account details" })).toHaveCount(0);

  await page.getByRole("button", { name: /Add account/ }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Add your email account" })).toBeVisible();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("heading", { name: "Add your email account" })).toHaveCount(0);
  expect(await focused(page)).toMatch(/Add account/);
});

test("K6: the mini month is one tab stop and the arrow keys move by day and week", async ({ page }) => {
  await page.clock.install({ time: new Date(2026, 10, 18, 10, 0) });
  await openInbox(page);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const mini = page.locator(".mini table");
  await expect(mini.locator("button[tabindex='0']")).toHaveCount(1);
  await mini.locator("button[tabindex='0']").focus();
  expect(await focused(page)).toMatch(/18 November|November 18/);
  await page.keyboard.press("ArrowDown");
  expect(await focused(page)).toMatch(/25 November|November 25/);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowDown");
  // Past the end of the grid: the next month opens with the day focused.
  await page.keyboard.press("ArrowDown");
  expect(await focused(page)).toMatch(/10 December|December 10/);
  await expect(page.locator(".mini .title")).toHaveText(/December 2026/);
});

test("K7: the composer's formatting bar is one tab stop", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const bar = page.getByRole("toolbar", { name: "Formatting" });
  await expect(bar.locator("button[tabindex='0']")).toHaveCount(1);
  await bar.getByRole("button", { name: "Bold" }).focus();
  await page.keyboard.press("ArrowRight");
  expect(await focused(page)).toBe("Italic");
});
