/**
 * Card ux-06: the fourth UX polish pass, checked in WebKit against the stub
 * bridge. U5, U7, U8 and U9 are follow-ups of the ux-03 audit.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock, noAutoOpen } from "./helpers";
import { calls } from "./helpers";
import { expectMessageSandbox } from "./sandbox";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

async function openContacts(page: Page) {
  await openInbox(page);
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect(page.getByText("Avery Example").first()).toBeVisible();
}

/** The last list of enabled menu commands the UI sent to the shell. */
function menuState(page: Page): Promise<string[] | null> {
  return page.evaluate(() => {
    const all = (window.__nomailerStub?.calls ?? []).filter((c) => c.method === "setMenuState");
    const last = all[all.length - 1];
    return last ? (last.args[0] as string[]) : null;
  });
}

function menu(page: Page, action: string): Promise<void> {
  return page.evaluate((a) => window.__nomailerStub?.emit("onMenuCommand", a), action);
}

/** Where the focus is: the region's id, or the element's accessible name. */
function focusedRegion(page: Page): Promise<string> {
  return page.evaluate(() => {
    const e = document.activeElement;
    if (!e || e === document.body) return "BODY";
    if (e.closest("#pane-folders")) return "folders";
    if (e.closest("#pane-list")) return "list";
    if (e.closest("#pane-reader")) return "reader";
    if (e.closest(".work > [role='toolbar']")) return "commands";
    return (e.getAttribute("aria-label") ?? e.textContent ?? "").trim();
  });
}

// ---- U7: the menu bar --------------------------------------------------------

test("U7: the menu state follows the selection", async ({ page }) => {
  await openInbox(page);
  await expect.poll(() => menuState(page)).toEqual(["new", "sync", "openFile", "myDay"]);
  const row = page.locator("button.row").first();
  await row.click();
  await expect.poll(() => menuState(page)).toEqual(
    expect.arrayContaining(["new", "sync", "reply", "replyAll", "forward", "flag", "moveTo", "delete"]),
  );
  const state = (await menuState(page)) ?? [];
  // Exactly one of the two read commands.
  expect(state.includes("markRead") !== state.includes("markUnread")).toBe(true);
  // Outside Mail, New Message belongs to the module's own command.
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect.poll(() => menuState(page)).toEqual(["sync", "openFile"]);
});

test("U7: a menu command runs the same handler as the command bar", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await expect.poll(() => menuState(page)).toContain("reply");
  await menu(page, "reply");
  await expect(page.locator("section.composer")).toBeVisible();
  expect(await calls(page)).toContain("createReply");
});

test("U7: Move to… from the menu opens the folder list; an unknown command does nothing", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await expect.poll(() => menuState(page)).toContain("moveTo");
  await menu(page, "bogus");
  await menu(page, "moveTo");
  await expect(page.getByRole("dialog").or(page.getByRole("menu")).first()).toBeVisible();
});

test("U7: a disabled command is ignored", async ({ page }) => {
  await openInbox(page);
  await expect.poll(() => menuState(page)).toEqual(["new", "sync", "openFile", "myDay"]);
  await menu(page, "delete");
  await page.waitForTimeout(100);
  const c = await calls(page);
  expect(c).not.toContain("deleteEmail");
  expect(c).not.toContain("deleteConversation");
});

// ---- U5: the status bar ------------------------------------------------------

test("U5: changes not saved in the status bar focus the notice", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listFailedChanges: [{ operationId: 7, action: "Move", subject: "Contract draft", error: "The server refused the change." }],
    };
  });
  await openInbox(page);
  const item = page.locator("footer.status").getByRole("button", { name: "1 change not saved" });
  await expect(item).toBeVisible();
  const color = await item.evaluate((e) => getComputedStyle(e).color);
  const danger = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.style.color = "var(--danger)";
    document.body.append(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  });
  expect(color).toBe(danger);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await item.click();
  await expect.poll(() => page.evaluate(() => document.activeElement?.id)).toBe("unsaved-changes");
});

test("U5: sign-in needed in the status bar brings the banner's button into focus", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      syncAccount: () => {
        // A typed sign-in error (ux-05): the banner follows the kind, not the wording.
        throw { kind: "auth", message: "The server refused the username or password. Check them in Settings." };
      },
    };
  });
  await openInbox(page);
  await page.getByRole("button", { name: /^Sync|Send and receive/ }).first().click().catch(() => {});
  const item = page.locator("footer.status").getByRole("button", { name: /sign-in needed/ });
  await expect(item).toBeVisible();
  await expect(item).toHaveText("Test account: sign-in needed");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await item.click();
  await expect(page.locator(".signin-banner")).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => !!document.activeElement?.closest(".signin-banner")))
    .toBe(true);
});

test("U5: nothing extra in the status bar when all is well", async ({ page }) => {
  await openInbox(page);
  await expect(page.locator("footer.status")).not.toContainText("not saved");
  await expect(page.locator("footer.status")).not.toContainText("sign-in needed");
});

// ---- U8: F6 ------------------------------------------------------------------

test("U8: F6 and Shift+F6 cycle the folder pane, list, reading pane and command bar", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await openInbox(page);
  await page.locator("button.row").first().click();
  await expect(page.locator("iframe.body, .thread").first()).toBeVisible();
  await page.locator("#pane-folders [data-folder][tabindex='0']").first().focus();
  const seen: string[] = [];
  for (let i = 0; i < 4; i++) {
    await page.keyboard.press("F6");
    seen.push(await focusedRegion(page));
  }
  expect(seen).toEqual(["list", "reader", "commands", "folders"]);
  // The list lands on its current row, the folder pane on the open folder.
  await page.keyboard.press("F6");
  expect(await page.evaluate(() => document.activeElement?.classList.contains("row"))).toBe(true);
  await page.keyboard.press("Shift+F6");
  expect(await page.evaluate(() => document.activeElement?.hasAttribute("data-folder"))).toBe(true);
  await page.keyboard.press("Shift+F6");
  expect(await focusedRegion(page)).toBe("commands");
});

test("U8: F6 skips the folder flyout while it is closed", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 800 });
  await openInbox(page);
  await page.locator("button.row").first().click();
  const seen: string[] = [];
  for (let i = 0; i < 4; i++) {
    await page.keyboard.press("F6");
    seen.push(await focusedRegion(page));
  }
  expect(seen).not.toContain("folders");
  expect(new Set(seen)).toEqual(new Set(["list", "reader", "commands"]));
});

test("U8: F6 works from the search field and does nothing outside Mail", async ({ page }) => {
  await openInbox(page);
  await page.getByLabel("Search mail, calendar and contacts").focus();
  await page.keyboard.press("F6");
  expect(await focusedRegion(page)).toBe("folders");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  const before = await page.evaluate(() => document.activeElement?.outerHTML);
  await page.keyboard.press("F6");
  expect(await page.evaluate(() => document.activeElement?.outerHTML)).toBe(before);
});

// ---- U9: Escape in the contact form ------------------------------------------

test("U9: Escape cancels a contact form with no changes", async ({ page }) => {
  await openContacts(page);
  await page.getByRole("button", { name: /New contact/ }).first().click();
  await expect(page.getByRole("region", { name: "New contact" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("region", { name: "New contact" })).toHaveCount(0);
});

test("U9: Escape asks first when something was changed, and Escape again keeps editing", async ({ page }) => {
  await openContacts(page);
  await page.getByRole("button", { name: /New contact/ }).first().click();
  const form = page.getByRole("region", { name: "New contact" });
  await page.keyboard.type("Robin");
  await page.keyboard.press("Escape");
  const ask = page.getByRole("alertdialog", { name: "Discard changes" });
  await expect(ask).toBeVisible();
  await expect(ask.getByRole("button", { name: "Keep editing" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  await expect(form).toBeVisible();
  await page.keyboard.press("Escape");
  await ask.getByRole("button", { name: "Discard" }).click();
  await expect(form).toHaveCount(0);
  expect(await calls(page)).not.toContain("createContact");
});

// ---- the single-message reader scrolls as one pane ----------------------------

test("reader: one message scrolls with its header; the frame does not scroll inside", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 700 });
  await page.addInitScript(() => {
    const long = `<!doctype html><html><body>${"<p>Line of the message body.</p>".repeat(200)}</body></html>`;
    window.__nomailerStubOverrides = {
      loadMessage: (id: unknown) => ({
        id: Number(id),
        subject: "A long message",
        from: [{ name: "Avery Example", email: "avery@example.test" }],
        to: [{ name: null, email: "pilot@example.test" }],
        cc: [],
        date: Math.floor(Date.now() / 1000),
        html: long,
        text: null,
        attachments: [],
        blockedRemote: 0,
        remotePolicy: "block",
      }),
    };
  });
  await openInbox(page);
  await page.locator("button.row").first().click();
  const frame = page.locator("article.reader iframe.body");
  await expectMessageSandbox(frame);
  await expect(page.frameLocator("article.reader iframe.body").locator("p").first()).toBeVisible();
  // The frame grows to its document.
  await expect.poll(() => frame.evaluate((f) => f.clientHeight)).toBeGreaterThan(2000);
  const reader = page.locator("article.reader");
  const sizes = await reader.evaluate((r) => ({ scroll: r.scrollHeight, client: r.clientHeight }));
  expect(sizes.scroll).toBeGreaterThan(sizes.client);
  // The wheel over the message scrolls the reader, header and all.
  const box = await frame.boundingBox();
  await page.mouse.move((box?.x ?? 0) + 100, (box?.y ?? 0) + 50);
  await page.mouse.wheel(0, 600);
  await expect.poll(() => reader.evaluate((r) => r.scrollTop)).toBeGreaterThan(0);
  const heading = await page.locator("article.reader h2").boundingBox();
  const top = await reader.boundingBox();
  expect((heading?.y ?? 0) + (heading?.height ?? 0)).toBeLessThan(top?.y ?? 0);
});
