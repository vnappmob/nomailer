/**
 * Word, Excel and PowerPoint attachments (card ux-142, D120): which of them
 * NoMailer shows in a window of its own, and which way a click opens them.
 * The other way is always in the file's menu.
 */
import type { CoreBridge, OfficeFile } from "../bridge/types.ts";
import { loadPrefs } from "./prefs.ts";

/** `shown`: NoMailer can show it. `legacy`: an Office file only another app can open. */
export type OfficeSupport = "shown" | "legacy" | null;
type OfficeApp = "Word" | "Excel" | "PowerPoint";

const FILES: Readonly<Record<string, [Exclude<OfficeSupport, null>, OfficeApp]>> = {
  docx: ["shown", "Word"],
  docm: ["shown", "Word"],
  xlsx: ["shown", "Excel"],
  xlsm: ["shown", "Excel"],
  pptx: ["shown", "PowerPoint"],
  pptm: ["shown", "PowerPoint"],
  doc: ["legacy", "Word"],
  xls: ["legacy", "Excel"],
  xlsb: ["legacy", "Excel"],
  ods: ["legacy", "Excel"],
  ppt: ["legacy", "PowerPoint"],
};

const ending = (name: string) => (name.includes(".") ? (name.split(".").pop() ?? "").toLowerCase() : "");
const entry = (name: string) => (Object.hasOwn(FILES, ending(name)) ? FILES[ending(name)] : undefined);

export const officeSupport = (name: string): OfficeSupport => entry(name)?.[0] ?? null;

export const OPEN_IN_APP = "Open in default app";
export const OPEN_HERE = "Open in NoMailer";

/**
 * What the shell answers when no app is registered for a file (`NO_APP` in
 * `apps/desktop/src/files.rs`; a test compares the two).
 */
export const NO_APP = "No app on this computer can open this file. Use Save instead.";

/** Whether an answer of "open" is that one, for a file the dialog is about. */
export const needsNoAppDialog = (name: string, answer: string | null): boolean => answer === NO_APP && entry(name) !== undefined;

/** "PowerPoint files (.pptx)", for the dialog. */
export const officeKindText = (name: string): string => `${entry(name)?.[1] ?? "Office"} files (.${ending(name)})`;

/** How the ways to open a file are offered here; `null` where NoMailer cannot show it. */
export function officeWays(bridge: Pick<CoreBridge, "showsOfficeFiles">, name: string): { here: boolean; other: string } | null {
  if (!bridge.showsOfficeFiles || officeSupport(name) !== "shown") return null;
  const here = loadPrefs(() => localStorage).officeFiles === "nomailer";
  return { here, other: here ? OPEN_IN_APP : OPEN_HERE };
}

/** Opens a file in its window; resolves to why not, or null. */
export async function openOffice(bridge: CoreBridge, file: OfficeFile, name: string): Promise<string | null> {
  try {
    await bridge.openOfficeFile(file, name);
    return null;
  } catch (e) {
    return e instanceof Error ? e.message : String(e);
  }
}
