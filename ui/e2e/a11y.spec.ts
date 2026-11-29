/**
 * Keyboard and screen-reader pass (card p4-22): a small set of
 * accessibility rules evaluated in the page on the main screens, against
 * the stub bridge. No third-party engine (axe-core is MPL-2.0); the rules
 * are listed in "Keyboard and screen-reader pass" in docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

/** The problems on the page, each as "rule: element". */
async function audit(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const problems: string[] = [];
    const describe = (el: Element) => {
      const id = el.id ? `#${el.id}` : "";
      const cls = el.getAttribute("class")?.split(/\s+/).filter((c) => !c.startsWith("svelte-")).slice(0, 2).join(".") ?? "";
      const text = (el.textContent ?? "").trim().slice(0, 30);
      return `<${el.tagName.toLowerCase()}${id}${cls ? "." + cls : ""}> ${text}`;
    };
    const hidden = (el: Element) => {
      if (el.closest("[aria-hidden='true'], [hidden], [inert]")) return true;
      const style = getComputedStyle(el);
      if (style.display === "none" || style.visibility === "hidden") return true;
      const box = (el as HTMLElement).getBoundingClientRect();
      return box.width === 0 && box.height === 0 && style.position !== "fixed";
    };
    const byIds = (ids: string | null) =>
      (ids ?? "")
        .split(/\s+/)
        .filter(Boolean)
        .map((id) => document.getElementById(id));
    const name = (el: Element): string => {
      const label = el.getAttribute("aria-label");
      if (label?.trim()) return label.trim();
      const by = el.getAttribute("aria-labelledby");
      if (by) {
        const text = byIds(by)
          .map((e) => e?.textContent ?? "")
          .join(" ")
          .trim();
        if (text) return text;
      }
      if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
        const labels = el.labels ? [...el.labels].map((l) => l.textContent ?? "").join(" ").trim() : "";
        if (labels) return labels;
        if (el instanceof HTMLInputElement && ["button", "submit", "reset"].includes(el.type) && el.value) return el.value;
        const placeholder = el.getAttribute("placeholder");
        if (placeholder?.trim()) return placeholder.trim();
      }
      if (el instanceof HTMLImageElement) return el.alt;
      const text = (el.textContent ?? "").trim();
      if (text) return text;
      const img = el.querySelector("img[alt]");
      if (img?.getAttribute("alt")) return img.getAttribute("alt") ?? "";
      return el.getAttribute("title")?.trim() ?? "";
    };
    const interactive = document.querySelectorAll(
      "button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=menuitem], [role=tab], [role=option], [role=checkbox], [role=switch], [role=combobox], [role=radio], [role=link], iframe",
    );
    for (const el of interactive) {
      if (hidden(el)) continue;
      if (el instanceof HTMLInputElement && el.type === "file") continue;
      if (!name(el)) problems.push(`name: ${describe(el)}`);
    }
    for (const img of document.querySelectorAll("img")) {
      if (hidden(img)) continue;
      if (!img.hasAttribute("alt")) problems.push(`alt: ${describe(img)}`);
    }
    const seen = new Map<string, number>();
    for (const el of document.querySelectorAll("[id]")) seen.set(el.id, (seen.get(el.id) ?? 0) + 1);
    for (const [id, n] of seen) if (n > 1 && id) problems.push(`duplicate id: #${id}`);
    for (const el of document.querySelectorAll("[tabindex]")) {
      if (Number(el.getAttribute("tabindex")) > 0) problems.push(`positive tabindex: ${describe(el)}`);
    }
    for (const el of document.querySelectorAll("[role=dialog], [role=alertdialog], dialog")) {
      if (hidden(el)) continue;
      if (!name(el) || (!el.getAttribute("aria-label") && !el.getAttribute("aria-labelledby"))) problems.push(`dialog name: ${describe(el)}`);
    }
    for (const attr of ["aria-labelledby", "aria-controls", "aria-describedby"]) {
      for (const el of document.querySelectorAll(`[${attr}]`)) {
        if (hidden(el)) continue;
        if (byIds(el.getAttribute(attr)).some((e) => e === null)) problems.push(`${attr} target: ${describe(el)}`);
      }
    }
    return problems;
  });
}

async function expectClean(page: Page, screen: string) {
  const problems = await audit(page);
  expect(problems, `${screen}:\n${problems.join("\n")}`).toEqual([]);
}

test("mail: the list, the reading pane and the context menu", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.locator("iframe.body").first()).toBeAttached();
  await expectClean(page, "mail");
  await page.locator("button.row").first().click({ button: "right" });
  await expect(page.getByRole("menu").first()).toBeVisible();
  await expectClean(page, "context menu");
});

test("the composer window", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator(".ProseMirror")).toBeVisible();
  await expectClean(page, "composer");
  await page.locator("#compose-subject").fill("Report attached");
  await page.getByRole("button", { name: /^Send/ }).click();
  await expect(page.getByRole("alertdialog")).toBeVisible();
  await expectClean(page, "attachment question");
});

test("the calendar and the event editor", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await expectClean(page, "calendar");
  await page.getByRole("button", { name: /New event/ }).first().click();
  await expect(page.getByRole("dialog").first()).toBeVisible();
  await expectClean(page, "event editor");
});

test("contacts and the contact form", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await page.getByText("Avery Example").first().click();
  await expectClean(page, "contacts");
  await page.getByRole("button", { name: "Edit" }).first().click();
  await expectClean(page, "contact form");
});

test("the Settings window pages", async ({ page }) => {
  await page.goto("/?window=settings");
  for (const p of ["General", "Appearance", "Calendar"]) {
    await page.getByRole("button", { name: p }).first().click();
    await expect(page.getByRole("heading", { name: p }).first()).toBeVisible();
    await expectClean(page, `settings ${p}`);
  }
});

test("the attachment preview is a named dialog reached by keyboard", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      loadMessage: () => ({
        subject: "Quarterly planning notes",
        from: [{ name: "Avery Example", email: "avery@example.test" }],
        to: [],
        cc: [],
        date: Math.floor(Date.now() / 1000),
        text: "Notes",
        html: "<!doctype html><html><head></head><body><p>Notes</p></body></html>",
        blockedRemote: 0,
        remotePolicy: "block",
        attachments: [{ index: 0, name: "notes.txt", contentType: "text/plain", size: 40, inline: false, shownInBody: false }],
      }),
    };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  const more = page.getByRole("button", { name: "More actions for notes.txt" });
  await more.focus();
  // Space opens the menu (on key up, so the menu does not see the key).
  await page.keyboard.press(" ");
  const item = page.getByRole("menuitem", { name: "Preview" });
  await expect(item).toBeVisible();
  await item.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "notes.txt" });
  await expect(dialog).toBeVisible();
  await expectClean(page, "preview");
  // Tab stays inside the dialog.
  for (let i = 0; i < 6; i++) await page.keyboard.press("Tab");
  expect(await page.evaluate(() => !!document.activeElement?.closest("[role=dialog]"))).toBe(true);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});
