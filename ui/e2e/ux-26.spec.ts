/**
 * Card ux-26: "Save all…" in the reading pane, against the stub bridge with
 * synthetic data ("Saving all attachments" in docs/02-architecture.md and
 * docs/06-design-system.md).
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

type Part = { index: number; name: string; shownInBody?: boolean };

/** The first Inbox message with these attachments; `saveAll` replaces the stub's answer. */
async function withAttachments(page: Page, parts: Part[], saveAll?: string) {
  await page.addInitScript(
    ({ parts, saveAll }) => {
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
          attachments: parts.map((p) => ({
            index: p.index,
            name: p.name,
            contentType: "text/plain",
            size: 40,
            inline: false,
            shownInBody: p.shownInBody ?? false,
          })),
        }),
        ...(saveAll ? { saveAllAttachments: () => JSON.parse(saveAll) } : {}),
      };
    },
    { parts, saveAll },
  );
}

const three: Part[] = [
  { index: 0, name: "notes.txt" },
  { index: 1, name: "chart.txt" },
  { index: 2, name: "plan.txt" },
];

test("Save all… saves every listed attachment and says where", async ({ page }) => {
  await withAttachments(page, three);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: "Save all…" }).click();
  await expect.poll(() => argsOf(page, "saveAllAttachments")).toHaveLength(1);
  const [[, indexes]] = await argsOf(page, "saveAllAttachments");
  expect(indexes).toEqual([0, 1, 2]);
  await expect(page.getByRole("status").filter({ hasText: "Saved 3 attachments to Reports." })).toBeVisible();
});

test("the attachment menu offers Save all… too", async ({ page }) => {
  await withAttachments(page, three);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: "More actions for chart.txt" }).click();
  await page.getByRole("menuitem", { name: "Save all…" }).click();
  await expect.poll(() => argsOf(page, "saveAllAttachments")).toHaveLength(1);
});

test("a single attachment has no Save all…", async ({ page }) => {
  await withAttachments(page, [{ index: 0, name: "notes.txt" }]);
  await page.goto("/");
  await page.locator("button.row").first().click();
  await expect(page.getByRole("button", { name: "More actions for notes.txt" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Save all…" })).toHaveCount(0);
  await page.getByRole("button", { name: "More actions for notes.txt" }).click();
  await expect(page.getByRole("menuitem", { name: "Save…" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Save all…" })).toHaveCount(0);
});

test("pictures shown in the body are left out until the reader asks for them", async ({ page }) => {
  await withAttachments(page, [
    { index: 0, name: "notes.txt" },
    { index: 1, name: "logo.png", shownInBody: true },
    { index: 2, name: "banner.png", shownInBody: true },
  ]);
  await page.goto("/");
  await page.locator("button.row").first().click();
  // One chip is shown, so there is nothing to save together.
  await expect(page.getByRole("button", { name: "Save all…" })).toHaveCount(0);
  await page.getByRole("button", { name: "2 pictures in the message" }).click();
  await page.getByRole("button", { name: "Save all…" }).click();
  await expect.poll(() => argsOf(page, "saveAllAttachments")).toHaveLength(1);
  expect((await argsOf(page, "saveAllAttachments"))[0][1]).toEqual([0, 1, 2]);
});

test("a failure is named, and a cancelled dialog leaves no notice", async ({ page }) => {
  await withAttachments(
    page,
    three,
    JSON.stringify({ folder: "Reports", saved: 2, failed: [{ name: "plan.txt", reason: "Cannot save the file: disk full." }] }),
  );
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: "Save all…" }).click();
  await expect(
    page.getByRole("status").filter({ hasText: "Saved 2 of 3 attachments to Reports. Not saved: plan.txt (Cannot save the file: disk full)." }),
  ).toBeVisible();
});

test("a cancelled folder dialog shows nothing", async ({ page }) => {
  await withAttachments(page, three, "null");
  await page.goto("/");
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: "Save all…" }).click();
  await expect.poll(() => argsOf(page, "saveAllAttachments")).toHaveLength(1);
  await expect(page.locator(".file-status")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Save all…" })).toBeEnabled();
});
