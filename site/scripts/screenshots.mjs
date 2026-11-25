// Screenshots of the app for the website, taken from the UI with the stub bridge (synthetic data
// only: `example.test` addresses, invented subjects), in Playwright's WebKit, light and dark.
//
// Needs `npm --prefix ui ci` and, once per machine, `npx --prefix ui playwright install webkit`.
// Run from the repository root:
//
//   node site/scripts/screenshots.mjs
//
// It starts the UI's Vite server in the e2e mode on port 5198 (`NOMAILER_SHOTS_PORT` changes it;
// 5173 belongs to the desktop app's development server, 5199 to the e2e tests) and writes
// PNG files to site/public/screenshots/.
import { spawn } from "node:child_process";
import { mkdir } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const ui = join(root, "ui");
const out = join(root, "site", "public", "screenshots");
const port = process.env.NOMAILER_SHOTS_PORT ?? "5198";
const base = `http://localhost:${port}`;

// Playwright is a dependency of the UI, not of the site.
const { webkit } = createRequire(join(ui, "package.json"))("@playwright/test");

async function waitForServer(url, ms = 60_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // Not up yet.
    }
    await new Promise((r) => setTimeout(r, 300));
  }
  throw new Error(`The UI server did not start on ${url}`);
}

// The stub's own message body is made for tests; the mail scene shows a plain synthetic letter
// instead, through the stub's override hook (`window.__nomailerStubOverrides`, see ui/src/bridge/stub.ts).
const LETTER = [
  "<p>Hi all,</p>",
  "<p>The agenda for next week's planning session is attached. Three things to settle:</p>",
  "<ol><li>Which projects carry over into the new quarter</li>",
  "<li>The budget for the warehouse move</li>",
  "<li>Who leads the customer survey</li></ol>",
  "<p>Please add your notes to the agenda before Thursday, so we can keep the meeting to an hour.</p>",
  "<p>Thanks,<br>Avery</p>",
].join("");
function overrideLetter(letter) {
  const style =
    ':where(body){margin:24px 28px;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;' +
    "font-size:14px;line-height:1.55;color:#13201e;overflow-wrap:break-word}";
  const html =
    '<!doctype html><html><head><meta charset="utf-8">' +
    "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">" +
    `<style>${style}</style></head><body>${letter}</body></html>`;
  window.__nomailerStubOverrides = {
    loadMessage: () => ({
      subject: "Quarterly planning notes",
      from: [{ name: "Avery Example", email: "avery@example.test" }],
      to: [{ name: "Pilot", email: "pilot@example.test" }],
      cc: [],
      date: Math.floor(Date.now() / 1000) - 3600, // seconds, as in the stub
      text: "The agenda for next week is attached.",
      html,
      blockedRemote: 0,
      remotePolicy: "ask",
      attachments: [],
    }),
  };
}

/** The scenes: each opens a view of the app and leaves it ready to capture. */
const scenes = {
  async mail(page) {
    await page.addInitScript(overrideLetter, LETTER);
    await page.goto(base);
    await page.locator("button.row").first().click();
    await page.getByText("Quarterly planning notes").last().waitFor();
  },
  async calendar(page) {
    await page.goto(base);
    await page.getByRole("button", { name: "Calendar" }).first().click();
  },
  async contacts(page) {
    await page.goto(base);
    await page.getByRole("button", { name: "Contacts" }).first().click();
    await page.getByText("Avery Example").first().click();
  },
};

const server = spawn("npx", ["vite", "--mode", "e2e", "--port", port, "--strictPort"], {
  cwd: ui,
  stdio: "ignore",
});
try {
  await waitForServer(base);
  await mkdir(out, { recursive: true });
  const browser = await webkit.launch();
  for (const scheme of ["light", "dark"]) {
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      deviceScaleFactor: 2,
      colorScheme: scheme,
      // A neutral zone, so the calendar does not show the machine's own.
      timezoneId: "UTC",
    });
    for (const [name, open] of Object.entries(scenes)) {
      const page = await context.newPage();
      await open(page);
      // No hover highlight in the picture; let fonts, frames and transitions settle.
      await page.mouse.move(0, 799);
      await page.waitForTimeout(800);
      const file = join(out, `${name}-${scheme}.png`);
      await page.screenshot({ path: file });
      console.log(file);
      await page.close();
    }
    await context.close();
  }
  await browser.close();
} finally {
  server.kill();
}
