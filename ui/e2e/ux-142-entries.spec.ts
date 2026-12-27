/**
 * Card ux-142 (D120), where Office files are opened from: the chip and its
 * menu in the reading pane, a message file, the composer and an event, the
 * setting, and the dialog when no app can open a file (screens
 * `office-entry-reader`, `office-entry-composer`, `office-setting`,
 * `office-no-app`). Against the stub bridge with synthetic data.
 */
import { expect, test, type Page } from "@playwright/test";
import { NO_APP } from "../src/lib/officeFiles";
import { pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate((m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args), method);

const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const FILES = ["contract.docx", "budget.xlsx", "review.pptx", "old.xls", "notes.txt"];

/** A message, a draft and an event with the same files; `noApp`: opening one elsewhere finds no app. */
async function withFiles(page: Page, { noApp = false, prefs = {} as Record<string, string> } = {}) {
  await pinClock(page);
  await page.addInitScript(
    ({ names, docx, answer, prefs }) => {
      for (const [k, v] of Object.entries(prefs)) localStorage.setItem(k, v);
      const save = (at: number) => (...args: unknown[]) => {
        const open = args[at];
        if (open && answer) throw new Error(answer);
        return "file";
      };
      window.__nomailerStubOverrides = {
        loadMessage: () => ({
          subject: "Files",
          from: [{ name: "Avery Example", email: "avery@example.test" }],
          to: [],
          cc: [],
          date: Math.floor(Date.now() / 1000) - 3600,
          text: "Files",
          html: null,
          blockedRemote: 0,
          remotePolicy: "block",
          attachments: names.map((name, index) => ({ index, name, contentType: docx, size: 2048, inline: false, shownInBody: false })),
        }),
        saveAttachment: save(2),
        saveEmlAttachment: save(2),
        saveEventAttachment: save(3),
        saveDraftAttachment: save(2),
      };
    },
    { names: FILES, docx: DOCX, answer: noApp ? NO_APP : null, prefs },
  );
}

async function openMessage(page: Page) {
  await page.goto("/");
  await page.locator("button.row").first().click();
}
const chip = (page: Page, name: string) => page.locator(".attachments, .files").locator("button", { hasText: name }).first();
const menuOf = async (page: Page, name: string) => {
  await page.getByRole("button", { name: `More actions for ${name}` }).first().click();
  return page.getByRole("menu").first();
};
const labels = async (page: Page, name: string) => (await menuOf(page, name)).getByRole("menuitem").allInnerTexts();

test("a click opens the file here, and the menu offers the default app", async ({ page }) => {
  await withFiles(page);
  await openMessage(page);
  await chip(page, "contract.docx").click();
  const [[file, name]] = (await argsOf(page, "openOfficeFile")) as [[{ kind: string; index: number }, string]];
  expect([file.kind, file.index, name]).toEqual(["message", 0, "contract.docx"]);
  expect(await argsOf(page, "saveAttachment")).toEqual([]);
  expect((await labels(page, "contract.docx")).slice(0, 3)).toEqual(["Open", "Open in default app", "Save…"]);
  await page.getByRole("menuitem", { name: "Open in default app" }).click();
  await expect.poll(async () => (await argsOf(page, "saveAttachment")).map((a) => a.slice(1))).toEqual([[0, true]]);
});

test("older formats and other files open as before", async ({ page }) => {
  await withFiles(page);
  await openMessage(page);
  for (const name of ["old.xls", "notes.txt"]) {
    expect(await labels(page, name)).not.toContain("Open in default app");
    await page.keyboard.press("Escape");
    await chip(page, name).click();
  }
  await expect.poll(async () => (await argsOf(page, "saveAttachment")).map((a) => a.slice(1))).toEqual([[3, true], [4, true]]);
  expect(await argsOf(page, "openOfficeFile")).toEqual([]);
});

test("with the system's app chosen, the two ways change places", async ({ page }) => {
  await withFiles(page, { prefs: { officeFiles: "system" } });
  await openMessage(page);
  await chip(page, "budget.xlsx").click();
  await expect.poll(async () => (await argsOf(page, "saveAttachment")).map((a) => a.slice(1))).toEqual([[1, true]]);
  expect((await labels(page, "budget.xlsx")).slice(0, 2)).toEqual(["Open", "Open in NoMailer"]);
  await page.getByRole("menuitem", { name: "Open in NoMailer" }).click();
  await expect.poll(async () => (await argsOf(page, "openOfficeFile")).length).toBe(1);
});

test("no app for a file: a dialog offers NoMailer, or Save for an older format", async ({ page }) => {
  await withFiles(page, { noApp: true, prefs: { officeFiles: "system" } });
  await openMessage(page);
  await chip(page, "review.pptx").click();
  const dialog = page.getByRole("alertdialog", { name: "No app can open this file" });
  await expect(dialog).toContainText("This computer has no app for PowerPoint files (.pptx). You can open review.pptx in NoMailer, or save it.");
  await expect(dialog.getByRole("button")).toHaveText(["Cancel", "Save…", "Open in NoMailer"]);
  await expect(dialog.getByRole("button", { name: "Open in NoMailer" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await argsOf(page, "openOfficeFile")).toEqual([]);
  await chip(page, "review.pptx").click();
  await dialog.getByRole("button", { name: "Open in NoMailer" }).click();
  await expect.poll(async () => (await argsOf(page, "openOfficeFile")).length).toBe(1);
  // The setting stays as it was.
  expect(await page.evaluate(() => localStorage.getItem("officeFiles"))).toBe("system");
  await chip(page, "old.xls").click();
  await expect(dialog).toContainText("This computer has no app for Excel files (.xls). You can save it instead.");
  await expect(dialog.getByRole("button")).toHaveText(["Cancel", "Save…"]);
  await dialog.getByRole("button", { name: "Save…" }).click();
  await expect.poll(async () => (await argsOf(page, "saveAttachment")).at(-1)?.slice(1)).toEqual([3, false]);
  // Another file keeps the plain line under the chips.
  await chip(page, "notes.txt").click();
  await expect(page.getByText(NO_APP)).toBeVisible();
  await expect(dialog).toHaveCount(0);
});

test("a message window and a message file name the file their own way", async ({ page }) => {
  await withFiles(page);
  await page.goto("/?window=message&email=1");
  await chip(page, "budget.xlsx").click();
  await expect.poll(() => argsOf(page, "openOfficeFile")).toEqual([[{ kind: "message", emailId: 1, index: 1 }, "budget.xlsx"]]);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.evaluate(
    (names) =>
      window.__nomailerStub?.emit("onFileDrop", {
        type: "opened",
        file: {
          token: "eml-1",
          name: "plan.eml",
          size: 1,
          message: {
            subject: "Files", from: [], to: [], cc: [], date: 0, text: "Files", html: null, blockedRemote: 0, remotePolicy: "block",
            attachments: names.map((name, index) => ({ index, name, contentType: "", size: 1, inline: false, shownInBody: false })),
          },
        },
      }),
    FILES,
  );
  const viewer = page.getByRole("dialog", { name: "Message file plan.eml" });
  await viewer.locator("button", { hasText: "review.pptx" }).first().click();
  await expect.poll(async () => (await argsOf(page, "openOfficeFile")).at(-1)).toEqual([{ kind: "eml", token: "eml-1", index: 2 }, "review.pptx"]);
});

test("the setting is in General, found by search, and kept", async ({ page }) => {
  await withFiles(page);
  await page.goto("/?window=settings#general");
  const box = page.getByRole("button", { name: "Open Office files in: NoMailer" });
  await box.click();
  const options = page.getByRole("listbox", { name: "Open Office files in" }).getByRole("option");
  await expect(options).toHaveCount(2);
  await expect(options.first()).toContainText("Opens in a window of its own. View only.");
  await options.nth(1).click();
  await expect(page.getByRole("button", { name: "Open Office files in: System default app" })).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("officeFiles"))).toBe("system");
  await page.getByRole("searchbox").first().fill("powerpoint");
  await expect(page.getByText("Open Office files in").first()).toBeVisible();
});

test("the composer opens, saves and removes a draft's Office file from its chip", async ({ page }) => {
  await withFiles(page, { noApp: true });
  await page.addInitScript(() => {
    const files = ["budget.xlsx", "photo.bin"].map((name, i) => ({ id: 7 + i, name, contentType: "", size: 2048, inline: false, cid: null }));
    Object.assign(window.__nomailerStubOverrides ?? {}, { listDraftAttachments: () => files });
  });
  await page.goto("/?window=composer&draft=100");
  await page.getByRole("list", { name: "Attachments" }).getByRole("button", { name: /^budget\.xlsx/ }).click();
  await expect.poll(() => argsOf(page, "openOfficeFile")).toEqual([[{ kind: "draft", draftId: 100, attachmentId: 7 }, "budget.xlsx"]]);
  expect(await labels(page, "budget.xlsx")).toEqual(["Open", "Open in default app", "Save…", "Remove"]);
  await page.getByRole("menuitem", { name: "Open in default app" }).click();
  const dialog = page.getByRole("alertdialog", { name: "No app can open this file" });
  await dialog.getByRole("button", { name: "Save…" }).click();
  await expect.poll(() => argsOf(page, "saveDraftAttachment")).toEqual([[100, 7, true], [100, 7, false]]);
  await expect(page.getByText("Saved file.")).toBeVisible();
  expect(await labels(page, "photo.bin")).not.toContain("Save…");
});

test("an event's Office file opens from its name and its menu", async ({ page }) => {
  await withFiles(page);
  await page.addInitScript(() => {
    const event = {
      eventId: 21, recurrenceId: null, calendarIds: [1], title: "Team meeting", description: null, location: null,
      start: "2027-03-12T10:00:00", end: "2027-03-12T11:00:00", timeZone: null, allDay: false, recurring: false, repeat: null, repeatCustom: false,
      reminderMinutes: 15, participants: [], organizer: null, myStatus: null, mayWrite: true, mayDelete: true, attendees: [], isOrganizer: true, canNotify: false,
      attachments: [{ key: "a1", name: "plan.docx", contentType: "", size: 2048, pending: false }], canAttach: true, maxAttachment: 1000,
    };
    Object.assign(window.__nomailerStubOverrides ?? {}, { "calendar.loadEvent": () => event });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.locator(".event", { hasText: "Team meeting" }).first().dispatchEvent("dblclick");
  const files = page.getByRole("group", { name: "Attachments" });
  await files.getByRole("button", { name: "plan.docx", exact: true }).click();
  await expect.poll(() => argsOf(page, "openOfficeFile")).toEqual([[{ kind: "event", eventId: 21, key: "a1" }, "plan.docx"]]);
  expect(await labels(page, "plan.docx")).toEqual(["Open", "Open in default app", "Save…"]);
  await page.getByRole("menuitem", { name: "Open in default app" }).click();
  await expect.poll(() => argsOf(page, "saveEventAttachment")).toEqual([[21, "a1", "plan.docx", true]]);
  await expect(files.getByRole("button", { name: "Remove plan.docx" })).toBeVisible();
});
