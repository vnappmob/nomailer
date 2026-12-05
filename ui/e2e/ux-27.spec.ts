/**
 * Card ux-27: Settings › Advanced › Moving from Outlook. Against the stub
 * bridge, which answers for a JMAP-style account unless a test overrides it.
 */
import { expect, test, type Page } from "@playwright/test";

const open = async (page: Page) => {
  await page.goto("/?window=settings#outlook");
  await expect(page.getByRole("heading", { name: "Moving from Outlook" })).toBeVisible();
};

test("Advanced is the last group of the navigation, after About NoMailer", async ({ page }) => {
  await page.goto("/?window=settings");
  const nav = page.getByRole("navigation", { name: "Settings" });
  const groups = await nav.locator("p.group").allTextContents();
  expect(groups.at(-1)).toBe("Advanced");
  const buttons = await nav.locator("button").allTextContents();
  expect(buttons.at(-2)).toContain("About NoMailer");
  expect(buttons.at(-1)).toContain("Moving from Outlook");
});

test("the page offers Import, Signatures and Rules for the chosen account and shares Density and Reading pane", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("combobox", { name: "Account" })).toBeEnabled();
  await expect(page.getByText("It is uploaded to")).toBeVisible();
  await page.getByRole("radio", { name: "Comfortable" }).click();
  await page.getByRole("radio", { name: "Bottom" }).click();
  expect(await page.evaluate(() => [localStorage.getItem("density"), localStorage.getItem("readingPane")])).toEqual([
    "comfortable",
    "bottom",
  ]);
  await page.getByRole("button", { name: "Import…" }).click();
  await expect(page.getByRole("heading", { name: "Import data files" })).toBeVisible();
  await page.getByRole("button", { name: "Moving from Outlook" }).click();
  await page.getByRole("button", { name: "Signatures…" }).click();
  await expect(page.getByRole("heading", { name: "Signatures" })).toBeVisible();
  await page.getByRole("button", { name: "Moving from Outlook" }).click();
  await page.getByRole("button", { name: "Rules…" }).click();
  await expect(page.getByRole("heading", { name: "Rules", exact: true })).toBeVisible();
});

test("an account that keeps its mail on this computer says so", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listAccounts: [{ id: 1, name: "Harbor Shop", username: "shop@example.test", isDefault: true, downloadsMail: true }],
    };
  });
  await open(page);
  await expect(page.getByText("It is kept in folders on this computer.")).toBeVisible();
  await expect(page.getByText("Rules run on this computer while mail downloads.")).toBeVisible();
});

test("the Rules row is left out when the account cannot have rules", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      getRules: {
        supported: false, script: null, base: "", expected: null, rows: [], folders: [], blocked: [], reserved: null,
        unreadable: null, pending: false, error: null, conflict: null, local: false,
      },
    };
  });
  await open(page);
  await expect(page.getByRole("button", { name: "Signatures…" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Rules…" })).toHaveCount(0);
});

test("the web client leaves out the .pst row", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubProps = { "settings.hiddenPages": ["general", "notifications", "privacy", "import"] };
  });
  await open(page);
  await expect(page.getByRole("button", { name: "Signatures…" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Import…" })).toHaveCount(0);
});

test("with no mail account the page asks for one and every step is off", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { listAccounts: [] };
  });
  await open(page);
  await expect(page.getByText("Add a mail account first.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Import…" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "Signatures…" })).toBeDisabled();
});

test("searching for outlook, pst, import or migrate lists the page", async ({ page }) => {
  await page.goto("/?window=settings");
  const box = page.getByPlaceholder("Search settings");
  for (const q of ["outlook", "pst", "import", "migrate"]) {
    await box.fill(q);
    await expect(page.getByRole("list", { name: "Search results" }).getByRole("button", { name: /Moving from Outlook/ })).toBeVisible();
  }
});

test("only the Moving from Outlook row is selected in the navigation, and its rows have icons", async ({ page }) => {
  await page.goto("/?window=settings#appearance");
  await page.getByRole("button", { name: "Moving from Outlook" }).click();
  await expect(page.getByRole("heading", { name: "Moving from Outlook" })).toBeVisible();
  const nav = page.getByRole("navigation", { name: "Settings" });
  await expect(nav.locator("button[aria-current='page']")).toHaveText("Moving from Outlook");
  await expect(nav.locator("button.active")).toHaveCount(1);
  await expect(page.locator("main .row-icon")).toHaveCount(5);
});
