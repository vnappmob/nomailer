import { expect, type Locator } from "@playwright/test";

/**
 * The exact `sandbox` of a message frame (D36, D37, D119). The stub bridge
 * stands for the desktop app, so the flag for email addresses is there on
 * macOS only.
 */
export async function expectMessageSandbox(frame: Locator) {
  const mac = await frame.page().evaluate(() => /Mac/.test(navigator.platform));
  await expect(frame).toHaveAttribute(
    "sandbox",
    mac ? "allow-same-origin allow-top-navigation-to-custom-protocols" : "allow-same-origin",
  );
}
