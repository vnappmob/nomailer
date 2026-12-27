import { expect, test, type Page } from "@playwright/test";

/**
 * What the window of Office files (card ux-142) uses of `amba-office-vue` that the package does not
 * promise: the classes and test ids it hides or styles, and members it exposes to its own parts. An
 * update that renames one of them fails here, not in front of a user. Each group names the option of
 * the package that would replace it.
 *
 * What should go with which version (told by its authors on 2026-12-26; check when it is there):
 * - 0.12, expected 2027-01-23 or later: a view-only mode, which may replace the bars hidden below and
 *   `readsOnly` in `ui/office/host.ts`; and limits in the session, beside those of
 *   `apps/desktop/src/office/check.rs`. The memory limit of the reader process stays.
 */
async function open(page: Page, file: string) {
  await page.goto(`/office.html?file=${file}`);
  await expect(page.getByRole("button", { name: /^Zoom \d+%/ })).toBeVisible();
}
const PARTS = {
  // Its own toolbars, tabs and Find: until it can be told to show only the file.
  "warehouse-budget-2027.xlsx": { hidden: [".canvas-footer", ".canvas-findbar"], used: [".canvas-sheet-viewer", ".sel-active.read-only"] },
  "contract-draft-v3.docx": { hidden: [".wpv-toolbar", ".wpv-findbar"], used: ["[data-testid='word-pages-viewer'][tabindex='0']", "[data-testid='word-pages-body']", ".wpv-page[data-page='0']"] },
  "q4-vendor-review.pptx": {
    hidden: [".sdv-toolbar", ".sdv-findbar"],
    used: [
      "[data-testid='slide-deck-viewer'][tabindex='0']",
      "[data-testid='slides-body'] .sdv-stage .slide-canvas:not(.slide-canvas--thumb)[data-slide='0']",
      // The list box of the small slides, until the package says so itself.
      ".sdv-thumbs[data-testid='slides-thumbs'] .sdv-thumb-list[role='listbox'] .sdv-thumb[data-slide='0'][aria-current='true'][role='option']",
    ],
  },
};
for (const [file, { hidden, used }] of Object.entries(PARTS))
  test(`the parts of the package this window relies on: ${file}`, async ({ page }) => {
    await open(page, file);
    await page.keyboard.press("ControlOrMeta+f");
    for (const part of hidden) {
      await expect(page.locator(part).first(), part).toBeAttached();
      await expect(page.locator(part).first(), part).toBeHidden();
    }
    for (const part of used) await expect(page.locator(part).first(), part).toBeAttached();
    // Nothing else of the package offers a command: every control on screen is the window's own or listed here.
    const controls = page.locator("main :is(button, input, select, [role=toolbar]):visible");
    expect(await controls.evaluateAll((all) => [...new Set(all.map((c) => c.className.toString().split(" ")[0]))])).toEqual(file.endsWith("pptx") ? ["sdv-thumb"] : []);
  });
test("the menu of a cell offers nothing that changes the file", async ({ page }) => {
  await open(page, "warehouse-budget-2027.xlsx");
  await page.locator(".canvas-sheet-viewer").click({ button: "right", position: { x: 160, y: 80 } });
  await expect(page.getByText("Copy", { exact: true })).toBeVisible();
  await expect(page.getByText(/Edit|Paste|Insert|Delete|Clear/)).toHaveCount(0);
});
