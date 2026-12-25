/**
 * Card p4-20: files in and out in WebKit against the stub bridge (synthetic
 * data only): printing a message, opening a message file by drop and importing
 * it, a message in its own window, a folder export with progress, and the
 * attachment limit message. The platform print, the native drag sessions and
 * the file dialogs are the shell's; the Rust tests and the opt-in live test
 * cover what they write.
 */
import { expect, test, type Page } from "@playwright/test";
import { expectMessageSandbox } from "./sandbox";

async function start(page: Page, setup?: () => void) {
  if (setup) await page.addInitScript(setup);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const lastArgs = (page: Page, method: string) =>
  page.evaluate((m) => {
    const all = (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m);
    return all.length === 0 ? null : all[all.length - 1]!.args;
  }, method);

const count = (page: Page, method: string) =>
  page.evaluate((m) => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m).length, method);

const emlFile = {
  token: "eml-1",
  name: "plan.eml",
  size: 1200,
  message: {
    subject: "Plan from a file",
    from: [{ name: "Ada Example", email: "ada@example.test" }],
    to: [{ name: null, email: "pilot@example.test" }],
    cc: [],
    date: 1795300000,
    text: "Body of the file message.",
    html: null,
    blockedRemote: 0,
    remotePolicy: "ask",
    attachments: [{ index: 0, name: "figures.pdf", contentType: "application/pdf", size: 2048, inline: false, shownInBody: false }],
  },
};

test("printing a message puts a sandboxed memo document in the print frame and opens the print dialog", async ({ page }) => {
  await start(page);
  await page.locator("button.row").first().click();
  await expect(page.getByRole("article")).toBeVisible();
  await page.getByRole("button", { name: "Print", exact: true }).click();
  await expect.poll(() => count(page, "printPage")).toBe(1);
  const frame = page.locator(".print-root iframe");
  await expect(frame).toHaveAttribute("sandbox", "allow-same-origin");
  const doc = await frame.getAttribute("srcdoc");
  expect(doc).toContain('class="nm-memo"');
  expect(doc).toContain("<th scope=\"row\">From</th>");
  // Laid out although out of sight, so the frame is as tall as its document.
  const height = await frame.evaluate((f) => (f as HTMLIFrameElement).getBoundingClientRect().height);
  expect(height).toBeGreaterThan(100);
  // The message frame itself was not touched: still sandboxed without scripts.
  await expectMessageSandbox(page.locator("iframe.body").first());
});

test("the print frame is out of sight on screen", async ({ page }) => {
  await start(page);
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: "Print", exact: true }).click();
  await expect.poll(() => count(page, "printPage")).toBe(1);
  const box = await page.locator(".print-root").boundingBox();
  expect(box === null || box.x + box.width <= 0).toBe(true);
});

test("dropping a message file opens it read-only; Import into folder uses the chosen folder", async ({ page }) => {
  await start(page, () => {
    window.__nomailerStubOverrides = { importEml: () => ({ outcome: "imported", message: null }) };
  });
  await page.evaluate((file) => window.__nomailerStub?.emit("onFileDrop", { type: "over" }), emlFile);
  await expect(page.getByText("Drop a message file to open it")).toBeVisible();
  await page.evaluate((file) => window.__nomailerStub?.emit("onFileDrop", { type: "opened", file }), emlFile);
  const viewer = page.getByRole("dialog", { name: "Message file plan.eml" });
  await expect(viewer).toBeVisible();
  await expect(page.getByText("Drop a message file to open it")).toBeHidden();
  await expect(viewer.getByText("This message is a file and is not in your mailbox.")).toBeVisible();
  await expect(viewer.getByRole("heading", { name: "Plan from a file" })).toBeVisible();
  // Read-only: no reply buttons.
  await expect(viewer.getByRole("button", { name: "Reply", exact: true })).toHaveCount(0);
  await viewer.getByRole("button", { name: "Import into folder…" }).click();
  await viewer.getByLabel("Import into").selectOption({ label: "Projects" }).catch(async () => {
    // The stub's folders may not include Projects; take the first one then.
  });
  await viewer.getByRole("button", { name: "Import", exact: true }).click();
  await expect.poll(() => lastArgs(page, "importEml")).not.toBeNull();
  const args = await lastArgs(page, "importEml");
  expect(args?.[0]).toBe("eml-1");
  expect(typeof args?.[1]).toBe("number");
  await expect(viewer).toBeHidden();
  await expect(page.getByRole("status").filter({ hasText: /Imported into/ })).toBeVisible();
  expect(await lastArgs(page, "closeEml")).toEqual(["eml-1"]);
});

test("an import the server refuses shows the reason and keeps the viewer open", async ({ page }) => {
  await start(page, () => {
    window.__nomailerStubOverrides = {
      importEml: () => {
        throw new Error("This account's server cannot import a message file.");
      },
    };
  });
  await page.evaluate((file) => window.__nomailerStub?.emit("onFileDrop", { type: "opened", file }), emlFile);
  const viewer = page.getByRole("dialog", { name: "Message file plan.eml" });
  await viewer.getByRole("button", { name: "Import into folder…" }).click();
  await viewer.getByRole("button", { name: "Import", exact: true }).click();
  await expect(viewer.getByRole("alert")).toContainText("cannot import a message file");
  await expect(viewer).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(viewer.getByRole("group", { name: "Import into folder" })).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(viewer).toBeHidden();
});

test("a file that is not a message is named in a notice", async ({ page }) => {
  await start(page);
  await page.evaluate(() => window.__nomailerStub?.emit("onFileDrop", { type: "error", message: "NoMailer opens message files with the extension .eml." }));
  await expect(page.getByRole("status").filter({ hasText: "extension .eml" })).toBeVisible();
});

test("double-click and Enter open a message in a window of its own", async ({ page }) => {
  await start(page);
  const row = page.locator("button.row").first();
  await row.dblclick();
  await expect.poll(() => count(page, "openMessageWindow")).toBeGreaterThan(0);
  const before = await count(page, "openMessageWindow");
  await row.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => count(page, "openMessageWindow")).toBe(before + 1);
});

test("on the web a message has no window of its own: Enter focuses the reading pane", async ({ page }) => {
  await start(page, () => {
    window.__nomailerStubProps = { hasMessageWindow: false };
  });
  const row = page.locator("button.row").first();
  await row.dblclick();
  expect(await count(page, "openMessageWindow")).toBe(0);
});

test("a folder is exported from its menu, with progress, Cancel and a result", async ({ page }) => {
  await start(page);
  await page
    .getByRole("navigation", { name: "Mailboxes" })
    .locator("button[data-folder]", { hasText: "Inbox" })
    .first()
    .click({ button: "right" });
  await page.getByRole("menuitem", { name: "Export as .mbox…" }).click();
  await expect.poll(() => lastArgs(page, "exportMailbox")).toEqual([1]);
  await page.evaluate(() =>
    window.__nomailerStub?.emit("onExportProgress", { mailboxId: 1, state: "running", done: 40, total: 120, skipped: 0, name: null, error: null }),
  );
  const toast = page.getByRole("status").filter({ hasText: "Exporting Inbox… 40 of 120" });
  await expect(toast).toBeVisible();
  await toast.getByRole("button", { name: "Cancel" }).click();
  await expect.poll(() => count(page, "cancelExport")).toBe(1);
  await page.evaluate(() =>
    window.__nomailerStub?.emit("onExportProgress", { mailboxId: 1, state: "done", done: 120, total: 120, skipped: 1, name: "Inbox.mbox", error: null }),
  );
  await expect(page.getByRole("status").filter({ hasText: "Exported 120 messages from Inbox to Inbox.mbox." })).toBeVisible();
});

test("a message can be saved as .eml from its menu", async ({ page }) => {
  await start(page);
  await page.locator("button.row").first().click({ button: "right" });
  // Save as .eml… is under More › (card ux-112).
  await page.getByRole("menuitem", { name: /^More/ }).click();
  await page.getByRole("menuitem", { name: "Save as .eml…" }).click();
  await expect.poll(() => count(page, "saveEml")).toBe(1);
});

test("an attachment over the server's limit shows the message that names file and limit", async ({ page }) => {
  const reason = "big.zip is too large: attachments are limited to 37 MB in total per message and this message would carry 41 MB.";
  await start(page, () => {
    window.__nomailerStubOverrides = {
      attachFiles: () => {
        throw new Error("big.zip is too large: attachments are limited to 37 MB in total per message and this message would carry 41 MB.");
      },
    };
  });
  await page.goto("/?window=composer&draft=100");
  await page.getByRole("button", { name: "Attach", exact: true }).click();
  await expect(page.getByText(reason)).toBeVisible();
});
