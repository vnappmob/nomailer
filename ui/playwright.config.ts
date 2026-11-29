import { defineConfig } from "@playwright/test";

/**
 * UI end-to-end tests in WebKit ("Test automation" in
 * docs/02-architecture.md, decision D35). Headless, against the Vite dev
 * server in the `e2e` mode (stub bridge) on port 5199 (`NOMAILER_E2E_PORT`
 * changes it); port 5173 belongs to
 * the desktop app's own development server. Run with `scripts/e2e.sh`.
 *
 * NOMAILER_E2E_BROWSER=chrome runs the same tests in the installed Google
 * Chrome instead, for writing tests without Playwright's WebKit; results
 * from it say nothing about WebKit. NOMAILER_E2E_BROWSER=firefox runs them in
 * Playwright's Firefox (`npx playwright install firefox` once, a separate
 * download), for the web client's Firefox users.
 */
const env = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env;
const chrome = env.NOMAILER_E2E_BROWSER === "chrome";
const firefox = env.NOMAILER_E2E_BROWSER === "firefox";
// NOMAILER_E2E_PORT lets sessions that run side by side each have a server of their own.
const port = env.NOMAILER_E2E_PORT ?? "5199";

export default defineConfig({
  testDir: "./e2e",
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${port}`,
    headless: true,
    viewport: { width: 1280, height: 800 },
    // The browser's own time zone; NOMAILER_E2E_TZ (an IANA name) runs the suite in another, for the
    // daylight-saving checks of "The clock" in docs/02-architecture.md. `TZ` does not reach WebKit.
    ...(env.NOMAILER_E2E_TZ ? { timezoneId: env.NOMAILER_E2E_TZ } : {}),
    ...(chrome
      ? { browserName: "chromium", channel: "chrome" }
      : firefox
        ? { browserName: "firefox" }
        : { browserName: "webkit" }),
  },
  webServer: {
    command: `npx vite --mode e2e --port ${port} --strictPort`,
    url: `http://localhost:${port}`,
    reuseExistingServer: true,
    timeout: 60_000,
  },
});
