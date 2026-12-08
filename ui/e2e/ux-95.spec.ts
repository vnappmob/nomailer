/**
 * Card ux-95 (D90): recipient chips at Outlook level, in the composer window
 * against the stub bridge: edit by double-click, drag between To, Cc and Bcc,
 * the chip menu, Check names when Send is pressed, removing a Recent
 * suggestion, and the warning for recipients outside the organization.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** The directory of the account is listed, so the external warning applies. */
async function withDirectory(page: Page) {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      directoryList: { state: "listed", refreshedAt: 1, entries: [] },
    };
  });
}

async function openComposer(page: Page) {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator("#compose-to")).toBeVisible();
}

async function addTo(page: Page, id: string, ...addresses: string[]) {
  for (const a of addresses) {
    await page.locator(id).fill(a);
    await page.locator(id).press("Enter");
  }
}

const chips = (page: Page, field: "to" | "cc" | "bcc") =>
  page.locator(`[data-rcpt-box="${field}"] [data-chip] .chip-name`).allTextContents();

test("double-click turns a chip into text; Enter reads it back, Escape cancels", async ({ page }) => {
  await openComposer(page);
  await addTo(page, "#compose-to", "Duc Pham <duc.pham@example.test>", "lan@example.test");
  expect(await chips(page, "to")).toEqual(["Duc Pham", "lan@example.test"]);

  await page.locator('[data-rcpt-box="to"] [data-chip]').first().dblclick();
  const edit = page.locator(".chip-edit");
  await expect(edit).toBeFocused();
  await expect(edit).toHaveValue("Duc Pham <duc.pham@example.test>");
  await edit.fill("Duc Pham <duc.pham@harbor.example.test>");
  await edit.press("Enter");
  await expect(edit).toHaveCount(0);
  expect(await chips(page, "to")).toEqual(["Duc Pham", "lan@example.test"]);
  await expect(page.locator('[data-rcpt-box="to"] [data-chip]').first()).toHaveAttribute("title", "duc.pham@harbor.example.test");

  await page.locator('[data-rcpt-box="to"] [data-chip]').first().dblclick();
  await page.locator(".chip-edit").fill("something else");
  await page.locator(".chip-edit").press("Escape");
  expect(await chips(page, "to")).toEqual(["Duc Pham", "lan@example.test"]);

  // Emptying the text removes the chip.
  await page.locator('[data-rcpt-box="to"] [data-chip]').nth(1).dblclick();
  await page.locator(".chip-edit").fill("");
  await page.locator(".chip-edit").press("Enter");
  expect(await chips(page, "to")).toEqual(["Duc Pham"]);
});

test("a chip chosen with the arrow keys is edited with Enter and removed with Backspace", async ({ page }) => {
  await openComposer(page);
  await addTo(page, "#compose-to", "a@example.test", "b@example.test");
  await page.locator("#compose-to").press("ArrowLeft");
  await expect(page.locator('[data-rcpt-box="to"] [data-chip]').nth(1)).toHaveClass(/selected/);
  await page.locator("#compose-to").press("ArrowLeft");
  await expect(page.locator('[data-rcpt-box="to"] [data-chip]').first()).toHaveClass(/selected/);
  await page.locator("#compose-to").press("Enter");
  await expect(page.locator(".chip-edit")).toHaveValue("a@example.test");
  await page.locator(".chip-edit").press("Escape");
  // Back in the input, the arrow chooses the last chip again.
  await page.locator("#compose-to").press("ArrowLeft");
  await page.locator("#compose-to").press("Backspace");
  expect(await chips(page, "to")).toEqual(["a@example.test"]);
});

test("a chip is dragged from To to Cc, reordered, and copied with Option", async ({ page }) => {
  await openComposer(page);
  await addTo(page, "#compose-to", "a@example.test", "b@example.test", "c@example.test");
  await page.getByRole("button", { name: "Cc/Bcc" }).click();
  await expect(page.locator("#compose-cc")).toBeVisible();

  const drag = async (from: Locator, to: Locator, option = false) => {
    const a = (await from.boundingBox())!;
    const b = (await to.boundingBox())!;
    await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
    await page.mouse.down();
    await page.mouse.move(a.x + a.width / 2 + 10, a.y + a.height / 2 + 10, { steps: 3 });
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 8 });
    if (option) await page.keyboard.down("Alt");
    await page.mouse.up();
    if (option) await page.keyboard.up("Alt");
  };

  await drag(page.locator('[data-rcpt-box="to"] [data-chip]').nth(1), page.locator('[data-rcpt-box="cc"]'));
  expect(await chips(page, "to")).toEqual(["a@example.test", "c@example.test"]);
  expect(await chips(page, "cc")).toEqual(["b@example.test"]);

  // Within a field: c dropped before a.
  const c = (await page.locator('[data-rcpt-box="to"] [data-chip]').nth(1).boundingBox())!;
  const a = (await page.locator('[data-rcpt-box="to"] [data-chip]').first().boundingBox())!;
  await page.mouse.move(c.x + c.width / 2, c.y + c.height / 2);
  await page.mouse.down();
  await page.mouse.move(c.x + 20, c.y + 6, { steps: 3 });
  await page.mouse.move(a.x + 4, a.y + a.height / 2, { steps: 8 });
  await page.mouse.up();
  expect(await chips(page, "to")).toEqual(["c@example.test", "a@example.test"]);

  // Option copies.
  await drag(page.locator('[data-rcpt-box="to"] [data-chip]').first(), page.locator('[data-rcpt-box="bcc"]'), true);
  expect(await chips(page, "to")).toEqual(["c@example.test", "a@example.test"]);
  expect(await chips(page, "bcc")).toEqual(["c@example.test"]);

  // A click without moving only chooses the chip.
  await page.locator('[data-rcpt-box="cc"] [data-chip]').click();
  await expect(page.locator('[data-rcpt-box="cc"] [data-chip]')).toHaveClass(/selected/);
  expect(await chips(page, "cc")).toEqual(["b@example.test"]);
  // The draft saved the new places.
  // Autosave runs five seconds after the last change.
  await expect.poll(async () => (await argsOf(page, "saveDraft")).length, { timeout: 15000 }).toBeGreaterThan(0);
  const saved = (await argsOf(page, "saveDraft")).at(-1)?.[1] as { to: string; cc: string; bcc: string };
  expect(saved).toMatchObject({ to: "c@example.test, a@example.test", cc: "b@example.test", bcc: "c@example.test" });
});

test("the chip menu edits, copies, removes and moves; Move to Cc shows a hidden Cc", async ({ page }) => {
  await openComposer(page);
  await addTo(page, "#compose-to", "a@example.test", "b@example.test");
  await expect(page.locator("#compose-cc")).toHaveCount(0);

  await page.locator('[data-rcpt-box="to"] [data-chip]').nth(1).click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Recipient" });
  await expect(menu.getByRole("menuitem")).toHaveText([/^Edit\s*↩\s*$/, /^Copy\s*⌘C\s*$/, /^Move to Cc\s*$/, /^Move to Bcc\s*$/, /^Check names\s*$/, /^Remove\s*⌫\s*$/]);
  await menu.getByRole("menuitem", { name: /Move to Cc/ }).click();
  await expect(page.locator("#compose-cc")).toBeVisible();
  expect(await chips(page, "to")).toEqual(["a@example.test"]);
  expect(await chips(page, "cc")).toEqual(["b@example.test"]);

  // In Cc the menu offers To and Bcc.
  await page.locator('[data-rcpt-box="cc"] [data-chip]').click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: /Move to/ })).toHaveText([/^Move to To\s*$/, /^Move to Bcc\s*$/]);
  await page.getByRole("menuitem", { name: "Remove" }).click();
  expect(await chips(page, "cc")).toEqual([]);

  await page.locator('[data-rcpt-box="to"] [data-chip]').click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Edit/ }).click();
  await expect(page.locator(".chip-edit")).toBeFocused();
});

test("Hide Cc/Bcc hides the empty fields and is disabled while they hold a recipient", async ({ page }) => {
  await openComposer(page);
  await page.getByRole("button", { name: "Cc/Bcc" }).click();
  const hide = page.getByRole("button", { name: "Hide Cc/Bcc" });
  await expect(hide).toBeEnabled();
  await addTo(page, "#compose-cc", "c@example.test");
  await expect(hide).toBeDisabled();
  await expect(hide).toHaveAttribute("title", "Remove the Cc and Bcc recipients first");
  await page.locator('[data-rcpt-box="cc"] .chip-x').click();
  await hide.click();
  await expect(page.locator("#compose-cc")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Cc/Bcc" })).toBeVisible();
});

const people = (page: Page) =>
  page.addInitScript(() => {
    const p = (name: string, email: string, kind: string) => ({ kind, name, email, detail: null, members: [] });
    const all = [
      p("Lan Nguyen", "lan.nguyen@example.test", "contact"),
      p("Lan Tran", "lan.tran@harbor.example.test", "recent"),
      p("Lan Pham", "lan.pham@example.test", "directory"),
      p("Bao Hoang", "bao@example.test", "contact"),
      p("Marta Ruiz", "marta@pilotusers.example.test", "recent"),
      p("Manh Le", "manh@harbor.example.test", "recent"),
    ];
    window.__nomailerStubOverrides = {
      ...(window.__nomailerStubOverrides ?? {}),
      suggestRecipients: (_a: unknown, q: unknown) => {
        const w = String(q).toLowerCase();
        const gone = (window as unknown as { __gone?: string[] }).__gone ?? [];
        return all.filter((s) => `${s.name} ${s.email}`.toLowerCase().includes(w) && !gone.includes(s.email));
      },
      dismissSuggestion: (_a: unknown, email: unknown) => {
        const w = window as unknown as { __gone?: string[] };
        w.__gone = [...(w.__gone ?? []), String(email)];
      },
    };
  });

test("Send checks names: one match becomes a chip, several open Check names", async ({ page }) => {
  await people(page);
  await openComposer(page);
  // Typed, not chosen: the field keeps the text when the focus leaves it.
  // A comma ends an entry without choosing a suggestion.
  await addTo(page, "#compose-to", "lan,", "bao,");
  await expect(page.locator('[data-rcpt-box="to"] .chip.unresolved')).toHaveCount(2);

  await page.getByRole("button", { name: /^Send/ }).click();
  const dialog = page.getByRole("dialog", { name: "Check names" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("More than one person matches “lan”");
  await expect(dialog).toContainText("1 of 1 · Send continues after you choose.");
  await expect(dialog.getByRole("radio")).toHaveCount(3);
  // "bao" had one match, so it is already a chip.
  expect(await chips(page, "to")).toEqual(["lan", "Bao Hoang"]);
  expect(await argsOf(page, "sendDraft")).toEqual([]);

  await dialog.getByRole("radio", { name: /Lan Tran/ }).click();
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const [sent] = await argsOf(page, "sendDraft");
  expect(sent?.[1]).toMatchObject({ to: "Lan Tran <lan.tran@harbor.example.test>, Bao Hoang <bao@example.test>" });
});

test("Check names: Cancel returns to the composer without sending; a name nothing matches stops Send", async ({ page }) => {
  await people(page);
  await openComposer(page);
  await addTo(page, "#compose-to", "lan,");
  await page.getByRole("button", { name: /^Send/ }).click();
  await page.getByRole("dialog", { name: "Check names" }).getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await argsOf(page, "sendDraft")).toEqual([]);

  await page.locator('[data-rcpt-box="to"] .chip-x').click();
  await addTo(page, "#compose-to", "nobody");
  await page.getByRole("button", { name: /^Send/ }).click();
  await expect(page.getByRole("alert")).toContainText("No contact matches “nobody”");
  expect(await argsOf(page, "sendDraft")).toEqual([]);
});

test("Check names is not on Cmd+K: that key inserts a link", async ({ page }) => {
  await people(page);
  await openComposer(page);
  await addTo(page, "#compose-to", "lan");
  await page.locator("#compose-to").press("Meta+k");
  await page.locator("#compose-to").press("Control+k");
  await expect(page.getByRole("dialog", { name: "Check names" })).toHaveCount(0);
});

test("a Recent suggestion is removed with ×, and with Shift+Backspace; others have no ×", async ({ page }) => {
  await people(page);
  await openComposer(page);
  await page.locator("#compose-to").fill("lan");
  const list = page.getByRole("listbox", { name: "To suggestions" });
  await expect(list.getByRole("option")).toHaveCount(3);
  await expect(list.locator("[role=option]").filter({ hasText: "Lan Nguyen" }).locator(".row-x")).toHaveCount(0);
  await expect(list.locator("[role=option]").filter({ hasText: "Lan Pham" }).locator(".row-x")).toHaveCount(0);

  const recent = list.locator("[role=option]").filter({ hasText: "Lan Tran" });
  await recent.hover();
  await expect(recent.getByRole("button", { name: "Remove Lan Tran from suggestions" })).toBeVisible();
  await recent.getByRole("button", { name: "Remove Lan Tran from suggestions" }).click();
  expect(await argsOf(page, "dismissSuggestion")).toEqual([[1, "lan.tran@harbor.example.test"]]);
  await expect(list.getByRole("option")).toHaveCount(2);
  // The chip was not added.
  expect(await chips(page, "to")).toEqual([]);

  await page.locator("#compose-to").fill("ma");
  await expect(list.getByRole("option")).toHaveCount(2);
  await page.locator("#compose-to").press("ArrowDown");
  await page.locator("#compose-to").press("Shift+Backspace");
  expect(await argsOf(page, "dismissSuggestion")).toHaveLength(2);
  await expect(list.getByRole("option")).toHaveCount(1);
  // A contact cannot be dismissed from here.
  await page.locator("#compose-to").fill("bao");
  await page.locator("#compose-to").press("Shift+Backspace");
  expect(await argsOf(page, "dismissSuggestion")).toHaveLength(2);
});

test("recipients outside the organization are named in a bar and marked; Remove them removes them", async ({ page }) => {
  await withDirectory(page);
  await openComposer(page);
  await addTo(page, "#compose-to", "Lan <lan@example.test>", "Manh Le <manh@harbor.test>");
  await page.getByRole("button", { name: "Cc/Bcc" }).click();
  await addTo(page, "#compose-cc", "Marta Ruiz <marta@pilot.test>", "Duc <duc@example.test>");
  const bar = page.getByRole("status").filter({ hasText: "outside your organization" });
  await expect(bar).toContainText("2 recipients are outside your organization: Manh Le, Marta Ruiz.");
  await expect(page.locator(".chip.ext")).toHaveCount(2);
  await expect(page.locator(".chip.ext .globe")).toHaveCount(2);

  await bar.getByRole("button", { name: "Remove them" }).click();
  await expect(bar).toHaveCount(0);
  expect(await chips(page, "to")).toEqual(["Lan"]);
  expect(await chips(page, "cc")).toEqual(["Duc"]);

  // It never blocks Send.
  await addTo(page, "#compose-to", "far@away.test");
  await expect(bar).toContainText("1 recipient is outside your organization: far@away.test.");
  await bar.getByRole("button", { name: "Dismiss" }).click();
  await expect(bar).toHaveCount(0);
  await expect(page.locator(".chip.ext")).toHaveCount(1);
  await page.getByRole("button", { name: /^Send/ }).click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
});

test("without an organization directory nobody is warned about", async ({ page }) => {
  await openComposer(page);
  await addTo(page, "#compose-to", "far@away.test");
  await expect(page.locator(".chip")).toHaveCount(1);
  await expect(page.locator(".chip.ext")).toHaveCount(0);
  await expect(page.getByText("outside your organization")).toHaveCount(0);
});
