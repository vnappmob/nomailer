/**
 * Card ux-93: the default font of new messages, replies and forwards
 * (Settings › Mail › Compose). Against the stub bridge with synthetic data.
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

async function savedBody(page: Page): Promise<string> {
  const saves = await argsOf(page, "saveDraft");
  const last = saves[saves.length - 1]?.[1] as { bodyHtml?: string } | undefined;
  return last?.bodyHtml ?? "";
}

test("Compose heads the Mail group and offers the system font first", async ({ page }) => {
  await page.goto("/?window=settings");
  const nav = page.getByRole("navigation", { name: "Settings" });
  const mail = await nav.locator("p.group").allTextContents();
  expect(mail).toContain("Mail");
  await nav.getByRole("button", { name: "Compose" }).click();
  await expect(page.getByRole("heading", { name: "Compose" })).toBeVisible();
  const font = page.getByRole("combobox", { name: "New messages font" });
  await expect(font).toHaveValue("");
  expect((await font.locator("option").allTextContents())[0]).toBe("System font (default)");
  await expect(page.getByRole("combobox", { name: "New messages size" })).toHaveValue("11");
});

test("a chosen font is remembered, and replies follow new messages until they get their own", async ({ page }) => {
  await page.goto("/?window=settings#compose");
  await page.getByRole("combobox", { name: "New messages font" }).selectOption({ label: "Arial" });
  await page.getByRole("combobox", { name: "New messages size" }).selectOption("12");
  await expect(page.getByRole("combobox", { name: "Replies and forwards font" })).toHaveValue("Arial, Helvetica, sans-serif");
  expect(await page.evaluate(() => localStorage.getItem("replyFontOwn"))).toBeNull();
  await page.getByRole("combobox", { name: "Replies and forwards size" }).selectOption("9");
  expect(await page.evaluate(() => localStorage.getItem("replyFontOwn"))).toBe("true");
  expect(JSON.parse((await page.evaluate(() => localStorage.getItem("replyFont"))) ?? "{}")).toEqual({
    family: "Arial, Helvetica, sans-serif",
    size: 9,
    colour: null,
  });
  await page.getByRole("button", { name: "Same as new messages" }).click();
  expect(await page.evaluate(() => localStorage.getItem("replyFontOwn"))).toBe("false");
});

test("Settings search finds the page", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByRole("searchbox").fill("default font");
  await expect(page.getByRole("button", { name: /Compose/ }).first()).toBeVisible();
});

test("a new message with the default font writes no font into the body", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.fill("Noon works for me.");
  await expect.poll(() => savedBody(page), { timeout: 15_000 }).toContain("Noon works for me.");
  expect(await savedBody(page)).not.toContain("font-");
});

test("a new message starts in the chosen font and sends it", async ({ page }) => {
  await page.addInitScript(() =>
    localStorage.setItem("composeFont", JSON.stringify({ family: "Georgia, serif", size: 14, colour: "#0070c0" })),
  );
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.fill("Noon works for me.");
  const look = await editor.evaluate((el) => {
    const s = getComputedStyle(el);
    return { family: s.fontFamily, size: s.fontSize };
  });
  expect(look.family).toContain("Georgia");
  expect(parseFloat(look.size)).toBeCloseTo((14 * 96) / 72, 1);
  await expect.poll(() => savedBody(page), { timeout: 15_000 }).toContain("Noon works for me.");
  const body = await savedBody(page);
  expect(body).toContain("font-family: Georgia, serif");
  expect(body).toContain("font-size: 14pt");
  expect(body).toContain("color: rgb(0, 112, 192)");
  // The toolbar shows the default at the cursor.
  await expect(page.getByRole("combobox", { name: "Font", exact: true })).toHaveValue("Georgia, serif");
});

test("text the author styled keeps its own font", async ({ page }) => {
  await page.addInitScript(() =>
    localStorage.setItem("composeFont", JSON.stringify({ family: "Georgia, serif", size: 11, colour: null })),
  );
  await page.goto("/?window=composer&draft=100");
  const editor = page.locator(".ProseMirror");
  await editor.fill("Own font");
  await editor.press("ControlOrMeta+a");
  await page.getByRole("combobox", { name: "Font", exact: true }).selectOption({ label: "Verdana" });
  await expect.poll(() => savedBody(page), { timeout: 15_000 }).toContain("Verdana");
  const body = await savedBody(page);
  expect(body).not.toContain("Georgia");
});

async function reply(page: Page) {
  await page.goto("/");
  await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Reply/ }).first().click();
  await expect(page.locator(".ProseMirror hr")).toHaveCount(1);
}

test("typing inside the original marks the comment with the name and the colour", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("commentMark", "true");
    localStorage.setItem("commentName", "Minh Tran");
  });
  await reply(page);
  const editor = page.locator(".ProseMirror");
  const target = editor.getByText("All checks passed.");
  await target.click();
  await page.keyboard.press("End");
  await page.keyboard.type("Done");
  await expect(editor).toContainText("[Minh Tran] Done");
  expect((await editor.innerText()).split("[Minh Tran]").length).toBe(2);
  await expect(editor.locator("span", { hasText: "[Minh Tran] Done" })).toHaveCSS("color", "rgb(0, 112, 192)");
  // Text above the rule is not a comment.
  await page.keyboard.press("ControlOrMeta+ArrowUp");
  await page.keyboard.type("Hi");
  await expect(editor.locator("p").first()).toHaveText("Hi");
});

test("a reply uses the font of replies and keeps the original as it was", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("composeFont", JSON.stringify({ family: "Georgia, serif", size: 11, colour: null }));
    localStorage.setItem("replyFontOwn", "true");
    localStorage.setItem("replyFont", JSON.stringify({ family: "Verdana, Geneva, sans-serif", size: 12, colour: null }));
    localStorage.setItem("commentColour", "null");
  });
  await reply(page);
  const editor = page.locator(".ProseMirror");
  await page.keyboard.type("Thanks");
  await expect.poll(() => savedBody(page), { timeout: 15_000 }).toContain("Thanks");
  const body = await savedBody(page);
  expect(body).toContain("font-family: Verdana, Geneva, sans-serif");
  expect(body).not.toContain("Georgia");
  // The header block and the original carry no font of their own.
  const original = body.slice(body.indexOf("<hr"));
  expect(original).not.toContain("font-");
  // In the editor the original is shown in the app's own look, not the reply font.
  const orig = await editor.getByText("All checks passed.").evaluate((el) => getComputedStyle(el).fontFamily);
  expect(orig).not.toContain("Verdana");
});
