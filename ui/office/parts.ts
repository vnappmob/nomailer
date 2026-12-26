/** What the three views share: the texts, and the parts the package asks a host for. */
import { h, ref, type FunctionalComponent } from "vue";

export const MAC = /mac/i.test(navigator.platform);
/** How the numbers and dates of a workbook are written, as Excel does it: as this computer writes them. */
export const LOCALE = navigator.language || "en";

/** The package's words in NoMailer's. */
export const OWN_TEXTS: Partial<Record<string, string>> = {
  office_locked: "View only",
  office_locked_tip: "NoMailer shows this file and never changes it. To edit it, open it in another app.",
  canvas_error: "This part could not be shown.",
  slides_slide_of: "Slide {slide} of {total}",
};
export const ownText = (key: string, params?: Record<string, unknown>): string | null =>
  OWN_TEXTS[key]?.replace(/\{(\w+)\}/g, (_, name: string) => String(params?.[name] ?? "")) ?? null;

/** The dialogs and the zoom buttons of the package belong to editing and to its own toolbars, which this window does not show. */
const Nothing: FunctionalComponent = () => h("span", { hidden: true });
export const NoZoom = Nothing;
export const dialog = { Dialog: Nothing, DialogContent: Nothing, DialogTitle: Nothing, DialogDescription: Nothing };

/** Nothing is typed here, so nothing waits when the window closes. */
export const closing = {
  held: () => null,
  lastWrites: async () => {},
  onWindowClose: () => {},
  typedBy: () => {},
  leaving: () => null,
  isOther: () => false,
  offerKept: () => {},
};

/** The choices the package would keep: no speaker notes, tracked changes as accepted. */
const CHOICES: Partial<Record<string, string>> = { notesOpen: "0", markup: "final" };
export const setting = { load: (name: string) => CHOICES[name] ?? null, save: () => {} };

/** Menu entries that would change the file are left out, not shown switched off. */
export const viewItems = <T extends { id: string }>(items: T[]): T[] => items.filter((i) => i.id !== "edit-cell");
export const history = { view: ref(null), close: () => {}, undo: () => {} };
