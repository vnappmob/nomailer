/**
 * Card p4-22, the smaller items of the gap review ("Smaller items" in
 * docs/02-architecture.md and docs/06-design-system.md): text zoom, contact
 * photos, attachments on events, the first day of the week, forward as
 * attachment, the missing-attachment warning, muting a conversation,
 * attachment preview and the spell-check language. Against the stub bridge
 * with synthetic data.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);
const PHOTO = `data:image/png;base64,${PNG.toString("base64")}`;
const MOD = process.platform === "darwin" ? "Meta" : "Control";

/** The first Inbox message with a text file and a picture attached. */
async function withAttachments(page: Page) {
  await page.addInitScript((pixel) => {
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      loadMessage: () => ({
        subject: "Quarterly planning notes",
        from: [{ name: "Avery Example", email: "avery@example.test" }],
        to: [{ name: "Pilot", email: "pilot@example.test" }],
        cc: [],
        date: Math.floor(Date.now() / 1000) - 3600,
        text: "Notes",
        html: "<!doctype html><html><head><style>body{}</style></head><body><p>Notes</p></body></html>",
        blockedRemote: 0,
        remotePolicy: "block",
        attachments: [
          { index: 0, name: "notes.txt", contentType: "text/plain", size: 40, inline: false, shownInBody: false },
          { index: 1, name: "chart.png", contentType: "image/png", size: 68, inline: false, shownInBody: false },
          { index: 2, name: "page.html", contentType: "text/html", size: 10, inline: false, shownInBody: false },
        ],
      }),
      attachmentData: (_id: unknown, index: unknown) =>
        Number(index) === 1
          ? Uint8Array.from(atob(pixel.split(",")[1] ?? ""), (c) => c.charCodeAt(0))
          : new TextEncoder().encode("Synthetic notes\nSecond line"),
    };
  }, PHOTO);
}

test("text zoom changes the message frame with Cmd/Ctrl + and 0, and is remembered", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row").first().click();
  const frame = page.locator("iframe.body").first();
  await expect(frame).toBeAttached();
  expect(await frame.getAttribute("srcdoc")).not.toContain("zoom:");
  await page.keyboard.press(`${MOD}+=`);
  await expect.poll(async () => frame.getAttribute("srcdoc")).toContain("html{zoom:1.1}");
  await page.keyboard.press(`${MOD}+=`);
  await expect.poll(async () => frame.getAttribute("srcdoc")).toContain("html{zoom:1.2}");
  expect(await page.evaluate(() => localStorage.getItem("textZoom"))).toBe("120");
  await expect(page.getByText("Text size 120%")).toBeVisible();
  // The composer's editor reads the root variable.
  expect(await page.evaluate(() => document.documentElement.style.getPropertyValue("--text-zoom"))).toBe("1.2");
  await page.reload();
  await page.locator("button.row").first().click();
  await expect.poll(async () => page.locator("iframe.body").first().getAttribute("srcdoc")).toContain("zoom:1.2");
  await page.keyboard.press(`${MOD}+0`);
  await expect.poll(async () => page.locator("iframe.body").first().getAttribute("srcdoc")).not.toContain("zoom:");
});

test("contact photos show in the message list and the reading pane", async ({ page }) => {
  await page.addInitScript((photo) => {
    window.__nomailerStubOverrides = {
      contactPhotos: (addresses: string[]) => (addresses.includes("avery@example.test") ? { "avery@example.test": photo } : {}),
    };
  }, PHOTO);
  await page.goto("/");
  const row = page.locator("button.row", { hasText: "Quarterly planning notes" });
  await expect(row.locator("img.avatar")).toHaveAttribute("src", PHOTO);
  await expect(page.locator("button.row", { hasText: "Lunch on Friday" }).locator("img.avatar")).toHaveCount(0);
  await row.click();
  await expect(page.locator(".reader img.avatar.photo")).toHaveAttribute("src", PHOTO);
});

test("a photo is set and removed in the contact form", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await page.getByText("Avery Example").first().click();
  await page.getByRole("button", { name: "Edit" }).first().click();
  await page.locator('input[type="file"][accept*="image/png"]').setInputFiles({ name: "me.png", mimeType: "image/png", buffer: PNG });
  await expect(page.locator(".form img.avatar")).toHaveAttribute("src", /^data:image\/png;base64,/);
  await expect(page.getByRole("button", { name: "Remove photo" })).toBeVisible();
  await page.getByRole("button", { name: /^Save/ }).first().click();
  await expect.poll(() => argsOf(page, "updateContact")).toHaveLength(1);
  const [[, input]] = (await argsOf(page, "updateContact")) as [unknown, { photoChanged: boolean; photo: string }][];
  expect(input.photoChanged).toBe(true);
  expect(input.photo).toMatch(/^data:image\/png;base64,/);

  await page.getByRole("button", { name: "Edit" }).first().click();
  await page.locator('input[type="file"][accept*="image/png"]').setInputFiles({ name: "me.png", mimeType: "image/png", buffer: PNG });
  await page.getByRole("button", { name: "Remove photo" }).click();
  await page.getByRole("button", { name: /^Save/ }).first().click();
  await expect.poll(() => argsOf(page, "updateContact")).toHaveLength(2);
  const second = ((await argsOf(page, "updateContact"))[1] as [unknown, { photoChanged: boolean; photo: string | null }])[1];
  expect(second).toMatchObject({ photoChanged: true, photo: null });
});

test("a file is attached to a new event and sent with its fields", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /New event/ }).first().click();
  await page.getByRole("textbox", { name: /Title/ }).first().fill("Review");
  await page.locator('.editor input[type="file"]').setInputFiles({ name: "agenda.txt", mimeType: "text/plain", buffer: Buffer.from("Agenda") });
  await expect(page.locator(".chip.file", { hasText: "agenda.txt" })).toBeVisible();
  await page.getByRole("button", { name: /^Save/ }).first().click();
  await expect.poll(() => argsOf(page, "calendar.createEvent")).toHaveLength(1);
  const [create] = await argsOf(page, "calendar.createEvent");
  const files = (create?.[2] as { attachments: { keep: string[]; add: { name: string; contentType: string; dataBase64: string }[] } }).attachments;
  expect(files.keep).toEqual([]);
  expect(files.add).toEqual([{ name: "agenda.txt", contentType: "text/plain", dataBase64: Buffer.from("Agenda").toString("base64") }]);
});

test("an event's attachments are previewed, opened and removed", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      "calendar.loadEvent": () => ({
        eventId: 21,
        recurrenceId: null,
        calendarIds: [1],
        title: "Team meeting",
        description: null,
        location: "Room 1",
        start: "2027-03-12T10:00:00",
        end: "2027-03-12T11:00:00",
        timeZone: null,
        allDay: false,
        recurring: false,
        repeat: null,
        repeatCustom: false,
        reminderMinutes: 15,
        participants: [],
        organizer: null,
        myStatus: null,
        mayWrite: true,
        mayDelete: true,
        attendees: [],
        isOrganizer: true,
        canNotify: false,
        attachments: [
          { key: "a1", name: "minutes.txt", contentType: "text/plain", size: 27, pending: false },
          { key: "a2", name: "plan.docx", contentType: "application/msword", size: 2048, pending: true },
        ],
        canAttach: true,
        maxAttachment: 1000,
      }),
    };
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.locator(".event", { hasText: "Team meeting" }).first().dispatchEvent("dblclick");
  const files = page.getByRole("group", { name: "Attachments" });
  await expect(files.getByText("minutes.txt")).toBeVisible();
  await expect(files.getByText("Waiting to upload")).toBeVisible();
  // Only previewable files offer Preview.
  await expect(files.getByRole("button", { name: "Preview plan.docx" })).toHaveCount(0);
  await files.getByRole("button", { name: "Preview minutes.txt" }).click();
  const dialog = page.getByRole("dialog", { name: "minutes.txt" });
  await expect(dialog.getByText("Synthetic event attachment.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await files.getByRole("button", { name: "Open minutes.txt" }).click();
  await expect.poll(() => argsOf(page, "saveEventAttachment")).toEqual([[21, "a1", "minutes.txt", true]]);
  // A file over the limit is refused before it is read.
  await page.locator('.editor input[type="file"]').setInputFiles({ name: "big.bin", mimeType: "application/octet-stream", buffer: Buffer.alloc(2000) });
  await expect(page.getByText(/big\.bin is too large to attach/)).toBeVisible();
  await files.getByRole("button", { name: "Remove plan.docx" }).click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => argsOf(page, "calendar.updateEvent")).toHaveLength(1);
  const [update] = await argsOf(page, "calendar.updateEvent");
  expect((update?.[3] as { attachments: unknown }).attachments).toEqual({ keep: ["a1"], add: [] });
});

test("weeks start on the day chosen in Settings", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("calendarWeekStart", "0"));
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const heads = page.locator(".side table thead th[scope=col]");
  await expect(heads.first()).toHaveText("Su");
  await expect(heads.last()).toHaveText("Sa");

  await page.goto("/?window=settings");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const select = page.getByRole("combobox", { name: "First day of the week" });
  await expect(select).toHaveValue("0");
  await select.selectOption("6");
  expect(await page.evaluate(() => localStorage.getItem("calendarWeekStart"))).toBe("6");
});

test("forward as attachment is offered in the context menu and the reading pane", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
  // Under More › in the context menu (card ux-112).
  await page.getByRole("menuitem", { name: /^More/ }).click();
  await page.getByRole("menuitem", { name: "Forward as attachment" }).click();
  await expect.poll(() => argsOf(page, "createReply")).toEqual([[13, "forwardAttachment"]]);
  await page.goto("/");
  await page.locator("button.row", { hasText: "Build report" }).click();
  await page.getByRole("button", { name: "Forward options" }).click();
  await page.getByRole("menuitem", { name: "Forward as attachment" }).click();
  await expect.poll(() => argsOf(page, "createReply")).toEqual([[13, "forwardAttachment"]]);
});

test("Send asks when the message mentions an attachment and none is attached", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");
  await page.locator("#compose-subject").fill("Báo cáo");
  await page.locator(".ProseMirror").fill("Em gửi anh file đính kèm.");
  await page.getByRole("button", { name: /^Send/ }).click();
  const question = page.getByRole("alertdialog", { name: "Did you mean to attach a file?" });
  await expect(question).toBeVisible();
  expect(await calls(page)).not.toContain("sendDraft");
  await question.getByRole("button", { name: "Attach file" }).click();
  await expect.poll(() => calls(page)).toContain("attachFiles");
  await page.getByRole("button", { name: /^Send/ }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Send anyway" }).click();
  await expect.poll(() => calls(page)).toContain("sendDraft");
});

test("a message without attachment words sends at once", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");
  await page.locator("#compose-subject").fill("Lunch");
  await page.locator(".ProseMirror").fill("Noon works for me.");
  await page.getByRole("button", { name: /^Send/ }).click();
  await expect.poll(() => calls(page)).toContain("sendDraft");
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
});

test("the composer checks spelling in the chosen language", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("spellLanguage", "vi"));
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator(".ProseMirror")).toHaveAttribute("lang", "vi");
  await expect(page.locator(".ProseMirror")).toHaveAttribute("spellcheck", "true");
  await expect(page.locator("#compose-subject")).toHaveAttribute("lang", "vi");
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: "General" }).first().click();
  const select = page.getByRole("combobox", { name: "Spell-check language" });
  await expect(select).toHaveValue("vi");
  await select.selectOption("en-GB");
  expect(await page.evaluate(() => localStorage.getItem("spellLanguage"))).toBe("en-GB");
});

test("a conversation is muted from the context menu and the reading pane, and shows it", async ({ page }) => {
  await page.goto("/");
  await page.locator("button.row", { hasText: "Lunch on Friday" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: /^More/ }).click();
  await page.getByRole("menuitem", { name: "Mute conversation" }).click();
  await expect.poll(() => argsOf(page, "muteConversation")).toEqual([[12, true]]);
  await expect(page.getByText("Conversation muted. New messages in it go to Archive.")).toBeVisible();
  await page.locator("button.row", { hasText: "Lunch on Friday" }).click();
  await page.getByRole("button", { name: "Mute conversation" }).click();
  await expect.poll(() => argsOf(page, "muteConversation")).toHaveLength(2);
});

test("a muted conversation shows the bell-off mark and offers Unmute", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listConversations: () => [
        {
          id: 12,
          subject: "Lunch on Friday",
          from: [{ name: "Blake Example", email: "blake@example.test" }],
          receivedAt: Math.floor(Date.now() / 1000) - 3600,
          unread: false,
          flagged: false,
          preview: "Shall we meet at noon?",
          muted: true,
          count: 1,
          unreadCount: 0,
        },
      ],
    };
  });
  await page.goto("/");
  const row = page.locator("button.row", { hasText: "Lunch on Friday" });
  await expect(row.getByLabel("Muted")).toBeVisible();
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: /^More/ }).click();
  await page.getByRole("menuitem", { name: "Unmute conversation" }).click();
  await expect.poll(() => argsOf(page, "muteConversation")).toEqual([[12, false]]);
});

test("attachments are previewed: text and pictures, with arrows; HTML is not offered", async ({ page }) => {
  await withAttachments(page);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: "More actions for notes.txt" }).click();
  await page.getByRole("menuitem", { name: "Preview" }).click();
  const dialog = page.getByRole("dialog", { name: "notes.txt" });
  await expect(dialog.locator("pre")).toHaveText("Synthetic notes\nSecond line");
  await expect(dialog.getByRole("button", { name: "Close preview" })).toBeFocused();
  await page.keyboard.press("ArrowRight");
  const picture = page.getByRole("dialog", { name: "chart.png" });
  await expect(picture.locator("img")).toHaveAttribute("src", /^blob:/);
  await expect(picture.getByRole("button", { name: "Next attachment" })).toHaveCount(0);
  await picture.getByRole("button", { name: "Previous attachment" }).click();
  await expect(page.getByRole("dialog", { name: "notes.txt" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "More actions for page.html" }).click();
  await expect(page.getByRole("menuitem", { name: "Preview" })).toHaveCount(0);
  await expect(page.getByRole("menuitem", { name: "Open" })).toBeVisible();
});

test("a PDF is drawn into canvases by PDF.js in its worker", async ({ page }) => {
  // A minimal one-page PDF with a line of text; offsets in the xref are computed below.
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
    "<< /Length 44 >>\nstream\nBT /F1 18 Tf 40 100 Td (Synthetic PDF) Tj ET\nendstream",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  ];
  let pdf = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((o, i) => {
    offsets.push(pdf.length);
    pdf += `${i + 1} 0 obj\n${o}\nendobj\n`;
  });
  const xref = pdf.length;
  pdf += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("")}`;
  pdf += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  await page.addInitScript((text) => {
    window.__nomailerStubOverrides = {
      loadMessage: () => ({
        subject: "Quarterly planning notes",
        from: [{ name: "Avery Example", email: "avery@example.test" }],
        to: [],
        cc: [],
        date: Math.floor(Date.now() / 1000),
        text: "PDF",
        html: "<!doctype html><html><head></head><body><p>PDF</p></body></html>",
        blockedRemote: 0,
        remotePolicy: "block",
        attachments: [{ index: 0, name: "report.pdf", contentType: "application/pdf", size: text.length, inline: false, shownInBody: false }],
      }),
      attachmentData: () => new TextEncoder().encode(text),
    };
  }, pdf);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: "More actions for report.pdf" }).click();
  await page.getByRole("menuitem", { name: "Preview" }).click();
  const canvas = page.getByRole("dialog", { name: "report.pdf" }).locator("canvas.page").first();
  // PDF.js is a large module loaded on first use; the dev server may take a while to serve it.
  await expect(canvas).toHaveAttribute("data-drawn", "1", { timeout: 30_000 });
  await expect.poll(() => canvas.evaluate((c: HTMLCanvasElement) => c.width)).toBeGreaterThan(0);
  // Something was drawn: at least one pixel is not white.
  await expect
    .poll(() =>
      canvas.evaluate((c: HTMLCanvasElement) => {
        const data = c.getContext("2d")?.getImageData(0, 0, c.width, c.height).data ?? new Uint8ClampedArray();
        for (let i = 0; i < data.length; i += 4) if (data[i]! < 200) return true;
        return false;
      }),
    )
    .toBe(true);
  expect(await canvas.getAttribute("data-failed")).toBeNull();
});

test("Settings offers the text size", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: "Appearance" }).first().click();
  const select = page.getByRole("combobox", { name: "Text size" });
  await expect(select).toHaveValue("100");
  await select.selectOption("150");
  expect(await page.evaluate(() => localStorage.getItem("textZoom"))).toBe("150");
});
