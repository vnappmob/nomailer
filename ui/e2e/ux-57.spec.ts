/**
 * Templates and quick text (card ux-57, D62) against the stub bridge: the
 * Settings page (list, new, edit, delete, import and export), and the
 * composer (Insert template, the Quick text menu and its shortcut, a typed
 * trigger, Save as template). The storage on the server, the sanitizing and
 * the queue are covered by Rust tests and the opt-in live test.
 */
import { expect, test, type Page } from "@playwright/test";

interface Recorded {
  method: string;
  args: unknown[];
}

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

test("the Settings page lists templates and quick text with their trigger", async ({ page }) => {
  await page.goto("/?window=settings#templates");
  await expect(page.getByRole("heading", { name: "Templates", level: 1 })).toBeVisible();
  const rows = page.getByTestId("template-row");
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText("Weekly status");
  await expect(rows.first()).toContainText("Status for the week");
  await expect(rows.nth(1)).toContainText("Thanks");
  await expect(rows.nth(1).locator("kbd")).toHaveText(";ty");
});

test("a new quick text with a trigger is saved through the bridge", async ({ page }) => {
  await page.goto("/?window=settings#templates");
  await page.getByRole("button", { name: "New quick text…" }).click();
  const dialog = page.getByRole("dialog", { name: "Quick text" });
  await dialog.getByLabel("Name").fill("Regards");
  await dialog.getByLabel("Trigger (optional)").fill(";kr");
  await dialog.locator(".ProseMirror").click();
  await page.keyboard.type("Kind regards,");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  const [[account, id, input]] = (await argsOf(page, "saveTemplate")) as [[number, number | null, Record<string, unknown>]];
  expect(account).toBe(1);
  expect(id).toBeNull();
  expect(input).toMatchObject({ kind: "quick-text", name: "Regards", trigger: ";kr", subject: "", to: "" });
  expect(String(input["html"])).toContain("Kind regards,");
  await expect(page.getByTestId("template-row")).toHaveCount(3);
});

test("a template is edited, exported and deleted after a confirmation", async ({ page }) => {
  await page.goto("/?window=settings#templates");
  const first = page.getByTestId("template-row").first();
  await first.getByRole("button", { name: "Edit…" }).click();
  const dialog = page.getByRole("dialog", { name: "Template" });
  await expect(dialog.getByLabel("Subject")).toHaveValue("Status for the week");
  await dialog.getByLabel("Name").fill("Friday status");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  const [[, id]] = (await argsOf(page, "saveTemplate")) as [[number, number | null]];
  expect(id).toBe(1);
  await expect(page.getByTestId("template-row").first()).toContainText("Friday status");

  await page.getByTestId("template-row").first().getByRole("button", { name: "Export…" }).click();
  await expect(page.getByRole("status")).toContainText("Template.eml");

  await page.getByTestId("template-row").first().getByRole("button", { name: "Delete…" }).click();
  await expect(page.getByTestId("template-row")).toHaveCount(2);
  await page.getByTestId("template-row").first().getByRole("button", { name: "Keep" }).click();
  await page.getByTestId("template-row").first().getByRole("button", { name: "Delete…" }).click();
  await page.getByTestId("template-row").first().getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page.getByTestId("template-row")).toHaveCount(1);
  expect(await argsOf(page, "deleteTemplate")).toEqual([[1]]);
});

test("a refusal from the core is shown in the sheet and nothing is closed", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      saveTemplate: () => {
        throw new Error("Another quick text already uses this trigger.");
      },
    };
  });
  await page.goto("/?window=settings#templates");
  await page.getByRole("button", { name: "New quick text…" }).click();
  const dialog = page.getByRole("dialog", { name: "Quick text" });
  await dialog.getByLabel("Name").fill("Dup");
  await dialog.locator(".ProseMirror").click();
  await page.keyboard.type("x");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog.getByRole("alert")).toContainText("already uses this trigger");
  await expect(dialog).toBeVisible();
});

test("the composer inserts a template: text, subject and recipients", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await page.getByRole("button", { name: "Insert template" }).click();
  const menu = page.getByTestId("template-menu");
  await expect(menu).toBeVisible();
  // Only templates here; the quick text is in the other menu.
  await expect(menu.getByRole("option")).toHaveCount(1);
  await menu.getByRole("option", { name: /Weekly status/ }).click();
  await expect(menu).toBeHidden();
  await expect(page.locator(".ProseMirror")).toContainText("Here is the status for this week.");
  await expect(page.locator("#compose-subject")).toHaveValue("Status for the week");
  await expect(page.locator("#compose-to")).toBeVisible();
  await expect(page.getByText("team@example.test")).toBeVisible();
});

test("the Quick text menu opens with Ctrl+J, filters, and inserts at the cursor", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await page.locator(".ProseMirror").click();
  await page.keyboard.type("Hello. ");
  await page.keyboard.press("Control+j");
  const menu = page.getByTestId("template-menu");
  await expect(menu).toBeVisible();
  await expect(menu.getByRole("searchbox")).toBeFocused();
  await page.keyboard.type("thx");
  await expect(menu.getByText("Nothing matches.")).toBeVisible();
  await menu.getByRole("searchbox").fill("than");
  await page.keyboard.press("Enter");
  await expect(menu).toBeHidden();
  await expect(page.locator(".ProseMirror")).toContainText("Hello. Thank you for your message.");
});

test("typing a trigger and a space inserts the quick text", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await page.locator(".ProseMirror").click();
  await page.keyboard.type("Hi ;ty");
  await page.keyboard.press("Space");
  const editor = page.locator(".ProseMirror");
  await expect(editor).toContainText("Hi Thank you for your message. I will reply shortly.");
  await expect(editor).not.toContainText(";ty");
  // Part of a word is not a trigger.
  await page.keyboard.type(" x;ty");
  await page.keyboard.press("Space");
  await expect(editor).toContainText("x;ty");
});

test("Save as template asks for a name and stores subject, text and recipients", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await page.locator("#compose-subject").fill("Quarterly report");
  await page.locator(".ProseMirror").click();
  await page.keyboard.type("Numbers attached.");
  await page.getByRole("button", { name: "Save as template" }).click();
  const dialog = page.getByRole("dialog", { name: "Save as template" });
  await expect(dialog.getByLabel("Name")).toHaveValue("Quarterly report");
  await dialog.getByLabel("Name").fill("Report");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  const [[, id, input]] = (await argsOf(page, "saveTemplate")) as [[number, number | null, Record<string, unknown>]];
  expect(id).toBeNull();
  expect(input).toMatchObject({ kind: "template", name: "Report", subject: "Quarterly report", trigger: null });
  expect(String(input["html"])).toContain("Numbers attached.");
});
