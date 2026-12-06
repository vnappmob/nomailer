/**
 * Card ux-91 (D89): the original of a reply or forward is part of the body,
 * after a rule and a From / Sent / To / Subject block, and can be edited in
 * place. A complex original stays in a read-only frame with "Edit original".
 * Against the stub bridge with synthetic data.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );
const lastFields = async (page: Page, method: string) => {
  const all = await argsOf(page, method);
  return (all.at(-1)?.[1] ?? null) as { bodyHtml: string; dropQuote?: boolean } | null;
};

async function answer(page: Page, item: "Reply" | "Forward") {
  await page.goto("/");
  await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: new RegExp(`^${item}`) }).first().click();
  await expect(page.locator(".ProseMirror hr")).toHaveCount(1);
}

test("a reply starts above the original's header block, and the original can be answered inline", async ({ page }) => {
  await answer(page, "Reply");
  const editor = page.locator(".ProseMirror");
  for (const label of ["From:", "Sent:", "To:", "Subject:"]) {
    await expect(editor.locator("strong", { hasText: label })).toBeVisible();
  }
  await expect(editor.getByText("All checks passed.")).toBeVisible();
  // The read-only frame is gone for ordinary mail.
  await expect(page.getByText("Sent below your message")).toHaveCount(0);
  await expect(page.locator("iframe.quote")).toHaveCount(0);

  // The cursor is on the empty line above the block.
  await page.keyboard.type("Thanks");
  await expect(editor.locator("p").first()).toHaveText("Thanks");

  // Typing inside the original changes it.
  await editor.getByText("All checks passed.").click();
  await page.keyboard.type(" Checked ");
  await expect(editor.locator("p", { hasText: "Checked" })).toContainText("checks");
  await page.keyboard.press("ControlOrMeta+s");
  await expect.poll(async () => (await lastFields(page, "saveDraft"))?.bodyHtml ?? "").toContain("Checked");
  const body = (await lastFields(page, "saveDraft"))!.bodyHtml;
  expect(body.indexOf("<p>Thanks</p>")).toBeGreaterThanOrEqual(0);
  expect(body.indexOf("<p>Thanks</p>")).toBeLessThan(body.indexOf("<hr"));
  expect(body).toContain("<strong>From:</strong> builds@example.test");
  expect((await lastFields(page, "saveDraft"))!.dropQuote).toBeUndefined();
});

test("a forward has the same block, editable, and no recipients yet", async ({ page }) => {
  await answer(page, "Forward");
  expect(await argsOf(page, "createReply")).toEqual([[13, "forward"]]);
  const editor = page.locator(".ProseMirror");
  await expect(editor.locator("strong", { hasText: "Subject:" })).toBeVisible();
  await expect(page.locator("iframe.quote")).toHaveCount(0);
  await editor.getByText("All checks passed.").click();
  await page.keyboard.type(" Note ");
  await expect(editor.locator("p", { hasText: "Note" })).toContainText("checks");
  await expect(page.locator("#compose-to")).toHaveValue("");
});

/** A reply to a newsletter as the core makes it: the header block in the body, the body in the frame. */
async function complexReply(page: Page) {
  await page.addInitScript(() => {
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
        bodyHtml:
          "<hr><p><strong>From:</strong> News &lt;news@example.test&gt;<br><strong>Sent:</strong> Wednesday, 25 November 2026 06:30<br>" +
          "<strong>To:</strong> Pilot &lt;pilot@example.test&gt;<br><strong>Subject:</strong> December offers</p>",
        quote:
          "<!doctype html><html><head><meta charset=\"utf-8\"></head><body><table><tr><td bgcolor=\"#1e3a5f\">Winter pallet sizes</td></tr></table></body></html>",
        quoteEditable: "<table><tbody><tr><td>Winter pallet sizes</td></tr></tbody></table>",
        isReply: true,
        sending: false,
      },
    };
  });
  await page.goto("/");
  await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Reply/ }).first().click();
  await expect(page.locator(".ProseMirror hr")).toHaveCount(1);
}

test("a complex original stays in the frame until Edit original moves it into the editor", async ({ page }) => {
  await complexReply(page);
  const frame = page.getByRole("region", { name: "Original message" });
  await expect(frame).toBeVisible();
  await expect(frame.getByText("The original keeps its layout and is sent as it is. Editing it may change the layout.")).toBeVisible();
  await expect(page.frameLocator("iframe.quote").getByText("Winter pallet sizes")).toBeVisible();
  await expect(page.locator(".ProseMirror").getByText("Winter pallet sizes")).toHaveCount(0);

  // Cancel has the focus; Escape keeps everything as it was.
  await frame.getByRole("button", { name: "Edit original" }).click();
  const dialog = page.getByRole("dialog", { name: "Edit the original message?" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("You can't switch back.", { exact: false })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(frame).toBeVisible();
  await expect(page.locator(".ProseMirror")).toBeVisible();

  await frame.getByRole("button", { name: "Edit original" }).click();
  await dialog.getByRole("button", { name: "Edit original" }).click();
  await expect(frame).toHaveCount(0);
  await expect(page.locator(".ProseMirror").getByText("Winter pallet sizes")).toBeVisible();
  await expect.poll(async () => (await lastFields(page, "saveDraft"))?.dropQuote).toBe(true);
  const saved = (await lastFields(page, "saveDraft"))!.bodyHtml;
  expect(saved.indexOf("Winter pallet sizes")).toBeGreaterThan(saved.indexOf("<strong>Subject:</strong>"));
});
