/**
 * Card p2-new-01 ("Native window behaviour"): what the UI decides, in
 * WebKit. The numbers refer to the checklist in the card's audit; what only
 * the shell decides is checked by `apps/desktop/tests/shell.rs`.
 */
import { expect, test } from "@playwright/test";
import { calls, lastPrevented, watchDefaults } from "./helpers";

test.beforeEach(async ({ page }) => {
  await watchDefaults(page);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
});

test("1: a right-click on the list background shows nothing", async ({ page }) => {
  const viewport = page.locator(".viewport");
  const box = (await viewport.boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height - 20, { button: "right" });
  expect(await lastPrevented(page, "contextmenu")).toBe(true);
  await expect(page.getByRole("menu")).toHaveCount(0);
});

test("2: a message row and a folder open the app's own menus", async ({ page }) => {
  await page.locator("button.row").first().click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: /Reply/ }).first()).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  const folder = page.locator(".tree").getByText("Projects", { exact: true });
  if (!(await folder.isVisible())) await page.getByRole("button", { name: "Show folders" }).click();
  await folder.click({ button: "right" });
  await expect(page.getByRole("menu")).toBeVisible();
});

test("3: text fields and the composer body keep the platform menu", async ({ page }) => {
  await page.getByLabel("Search mail, calendar and contacts").click({ button: "right" });
  expect(await lastPrevented(page, "contextmenu")).toBe(false);
  // The composer is a window of its own (`?window=composer`).
  await page.goto("/?window=composer&draft=100");
  const body = page.locator(".ProseMirror");
  await body.click({ button: "right" });
  expect(await lastPrevented(page, "contextmenu")).toBe(false);
});

test("4: selected subject text keeps the platform menu; chrome text is not selectable", async ({ page }) => {
  await page.locator("button.row").first().click();
  const subject = page.locator(".selectable").first();
  await expect(subject).toBeVisible();
  expect(await subject.evaluate((e) => getComputedStyle(e).webkitUserSelect || getComputedStyle(e).userSelect)).not.toBe(
    "none",
  );
  // Select with the mouse, as a user does: the row now takes focus when
  // clicked (a roving tab stop, ux-01), and a selection made by script
  // while it has focus is dropped when the right-click moves the focus.
  await subject.click({ clickCount: 3 });
  expect(await page.evaluate(() => String(window.getSelection()))).not.toBe("");
  await subject.click({ button: "right" });
  expect(await lastPrevented(page, "contextmenu")).toBe(false);
  const body = await page.evaluate(() => {
    const s = getComputedStyle(document.body);
    return { select: s.webkitUserSelect || s.userSelect, cursor: s.cursor };
  });
  expect(body).toEqual({ select: "none", cursor: "default" });
});

for (const [name, path] of [
  ["main", "/"],
  ["settings", "/?window=settings"],
  ["reminders", "/?window=reminders"],
  ["composer", "/?window=composer&draft=100"],
] as const) {
  test(`8: no page bounce in the ${name} window; every scroller contains its own`, async ({ page, browserName }) => {
    test.skip(browserName !== "webkit", "the rule is for WebKit on macOS only (ux-131)");
    await page.goto(path);
    await page.waitForTimeout(500);
    const result = await page.evaluate(() => {
      const bad: string[] = [];
      for (const e of document.querySelectorAll("*")) {
        const s = getComputedStyle(e);
        if (/(auto|scroll)/.test(s.overflowY) && s.overscrollBehaviorY === "auto") bad.push(`${e.tagName}.${e.className}`);
      }
      return {
        html: getComputedStyle(document.documentElement).overscrollBehaviorY,
        body: getComputedStyle(document.body).overscrollBehaviorY,
        bad,
      };
    });
    expect(result).toEqual({ html: "none", body: "none", bad: [] });
  });
}

test("9: Cmd+R replies, Option+Cmd+I asks for the developer tools, F5 does nothing", async ({ page }) => {
  await page.evaluate(() => ((window as unknown as { marker: number }).marker = 1));
  await page.locator("button.row").first().click();
  await page.keyboard.press("Meta+r");
  await expect.poll(() => calls(page)).toContain("createReply");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Meta+Alt+i");
  await expect.poll(() => calls(page)).toContain("openDevtools");
  await page.keyboard.press("F5");
  expect(await lastPrevented(page, "keydown")).toBe(true);
  expect(await page.evaluate(() => (window as unknown as { marker?: number }).marker)).toBe(1);
});

test("11: UI images and links do not drag; message rows still do", async ({ page }) => {
  const result = await page.evaluate(() => {
    const drag = (el: Element) => {
      const e = new DragEvent("dragstart", { bubbles: true, cancelable: true });
      el.dispatchEvent(e);
      return e.defaultPrevented;
    };
    const img = document.createElement("img");
    const a = document.createElement("a");
    a.href = "#x";
    document.body.append(img, a);
    const out = {
      img: drag(img),
      link: drag(a),
      row: drag(document.querySelector("button.row")!),
      // The cancelled dragstart is what stops the drag in every engine; the
      // CSS property is WebKit's own and only checked where it exists (not Firefox).
      imgStyle: CSS.supports("-webkit-user-drag", "none") ? getComputedStyle(img).webkitUserDrag : "none",
    };
    img.remove();
    a.remove();
    return out;
  });
  expect(result).toEqual({ img: true, link: true, row: false, imgStyle: "none" });
});

test("12: a file dropped on the list is ignored", async ({ page }) => {
  const before = (await calls(page)).length;
  const result = await page.evaluate(() => {
    const data = new DataTransfer();
    data.items.add(new File(["x"], "note.txt", { type: "text/plain" }));
    const target = document.querySelector(".viewport")!;
    const over = new DragEvent("dragover", { bubbles: true, cancelable: true, dataTransfer: data });
    target.dispatchEvent(over);
    const drop = new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: data });
    target.dispatchEvent(drop);
    return { over: over.defaultPrevented, drop: drop.defaultPrevented, effect: data.dropEffect };
  });
  expect(result).toEqual({ over: true, drop: true, effect: "none" });
  expect((await calls(page)).slice(before)).toEqual([]);
});

test("12: an image dropped into the composer is still inserted, into the body since p4-18", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const body = page.locator(".ProseMirror");
  await expect(body).toBeVisible();
  await body.evaluate((el) => {
    const data = new DataTransfer();
    const png = Uint8Array.from(
      atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="),
      (c) => c.charCodeAt(0),
    );
    data.items.add(new File([png], "dot.png", { type: "image/png" }));
    const r = el.getBoundingClientRect();
    for (const type of ["dragenter", "dragover", "drop"]) {
      el.dispatchEvent(
        new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data, clientX: r.x + 5, clientY: r.y + 5 }),
      );
    }
  });
  await expect(body.locator("img[src]")).toHaveCount(1);
  expect(await calls(page)).not.toContain("attachImage");
});
