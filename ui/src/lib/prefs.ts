/**
 * Appearance preferences: theme, density, the form of the command bar,
 * sender images and conversation grouping. They are per installation and
 * kept in `localStorage`, which the main window and the Settings window
 * share; see "Agreed shell" in docs/06-design-system.md.
 *
 * A failed read gives the default and a failed write keeps the choice until
 * the app closes, because these are conveniences, never mail data.
 */

import { DEFAULT_COMMENT, parseCommentColour } from "./commentMark.ts";
import {
  DEFAULT_COMPOSE_FONT,
  parseColour,
  parseFamily,
  parseSize,
  type ComposeFont,
} from "./composeDefaults.ts";
import { DEFAULT_WHEN_OPENS, parseWhenOpens, type WhenOpens } from "./openFolder.ts";
import { DEFAULT_ZOOM, parseZoom } from "./textZoom.ts";

export type Theme = "system" | "light" | "dark";
export type Density = "compact" | "comfortable";
export type CommandBar = "ribbon" | "simplified";
export type ReadingPane = "right" | "bottom" | "off";
/** Seconds a message stays open before it is marked as read; 0 at once, -1 never. */
export type MarkReadDelay = number;

/** The delays the Settings window offers. */
export const MARK_READ_CHOICES: readonly MarkReadDelay[] = [0, 1, 3, 5, 10, -1];

/** Seconds a sent message waits so that Send can be undone; 0 sends at once (card p4-13). */
export type UndoSend = number;

/** The delays the Settings window offers. */
export const UNDO_SEND_CHOICES: readonly UndoSend[] = [0, 5, 10, 30];

/** Settings, Mail, "Read receipts" (card p4-14): show the bar, never send, or send where allowed. */
export type ReadReceipts = "ask" | "never" | "always";

/** Settings, General, "Open Office files in" (card ux-142, D120). */
export type OfficeFilesIn = "nomailer" | "system";

export interface Prefs {
  theme: Theme;
  density: Density;
  commandBar: CommandBar;
  /** Sender initials in the message list; on by default (D28). */
  senderImages: boolean;
  /** Web and email addresses written as plain text in a message are links; on by default (card ux-140). */
  textLinks: boolean;
  /** What a click on an attached Word, Excel or PowerPoint file opens it in (card ux-142). */
  officeFiles: OfficeFilesIn;
  /** One row per conversation instead of one per message. */
  conversations: boolean;
  readingPane: ReadingPane;
  /** Which message opens with a folder (card ux-29). */
  whenFolderOpens: WhenOpens;
  markReadAfter: MarkReadDelay;
  undoSend: UndoSend;
  /** What a read-receipt request does when a message is opened (card p4-14). */
  readReceipts: ReadReceipts;
  /** Under "Always send", also for senders outside the account's own domains. */
  receiptsOutside: boolean;
  /** The follow-up menu's quick choices set a 09:00 reminder (card p4-23); on by default. */
  followUpReminders: boolean;
  /** Text zoom of the reading pane and composer, in percent (card p4-22). */
  textZoom: number;
  /** The composer's spell-check language tag; empty for the system's choice (card p4-22). */
  spellLanguage: string;
  /** The font of new messages (card ux-93): the system font at 11 pt unless chosen. */
  composeFont: ComposeFont;
  /** Replies and forwards have a font of their own; off, they use `composeFont`. */
  replyOwn: boolean;
  replyFont: ComposeFont;
  /** Mark the text typed inside the original of a reply with the author's name (card ux-93). */
  commentMark: boolean;
  /** The name for it; empty for the sending identity's display name. */
  commentName: string;
  /** The colour of that text; `null` is Automatic. */
  commentColour: string | null;
}

/** The spell-check languages Settings offers (card p4-22); "" is the system's choice. */
export const SPELL_LANGUAGES: readonly { tag: string; label: string }[] = [
  { tag: "", label: "System default" },
  { tag: "en-US", label: "English (US)" },
  { tag: "en-GB", label: "English (UK)" },
  { tag: "vi", label: "Vietnamese" },
  { tag: "fr", label: "French" },
  { tag: "de", label: "German" },
  { tag: "es", label: "Spanish" },
];

/** localStorage keys. `density` and `groupByConversation` predate this module. */
export const KEYS: Readonly<Record<keyof Prefs, string>> = {
  theme: "theme",
  density: "density",
  commandBar: "commandBar",
  senderImages: "senderImages",
  textLinks: "textLinks",
  officeFiles: "officeFiles",
  conversations: "groupByConversation",
  readingPane: "readingPane",
  whenFolderOpens: "whenFolderOpens",
  markReadAfter: "markReadAfter",
  undoSend: "undoSendSeconds",
  readReceipts: "readReceipts",
  receiptsOutside: "readReceiptsOutside",
  followUpReminders: "followUpReminders",
  textZoom: "textZoom",
  spellLanguage: "spellLanguage",
  composeFont: "composeFont",
  replyOwn: "replyFontOwn",
  replyFont: "replyFont",
  commentMark: "commentMark",
  commentName: "commentName",
  commentColour: "commentColour",
};

export const DEFAULTS: Readonly<Prefs> = {
  theme: "system",
  density: "compact",
  commandBar: "ribbon",
  senderImages: true,
  textLinks: true,
  officeFiles: "nomailer",
  conversations: true,
  readingPane: "right",
  whenFolderOpens: DEFAULT_WHEN_OPENS,
  markReadAfter: 0,
  undoSend: 0,
  readReceipts: "ask",
  receiptsOutside: false,
  followUpReminders: true,
  textZoom: DEFAULT_ZOOM,
  spellLanguage: "",
  composeFont: DEFAULT_COMPOSE_FONT,
  replyOwn: false,
  replyFont: DEFAULT_COMPOSE_FONT,
  commentMark: DEFAULT_COMMENT.mark,
  commentName: DEFAULT_COMMENT.name,
  commentColour: DEFAULT_COMMENT.colour,
};

type StorageLike = Pick<Storage, "getItem" | "setItem">;

function read(storage: () => StorageLike, key: string): string | null {
  try {
    return storage().getItem(key);
  } catch {
    return null;
  }
}

/** A stored delay; anything that is not one of the offered choices is "at once". */
export function parseDelay(raw: string | null): MarkReadDelay {
  const n = raw === null ? Number.NaN : Number(raw);
  return MARK_READ_CHOICES.includes(n) ? n : DEFAULTS.markReadAfter;
}

/** A stored undo-send delay; anything that is not one of the offered choices is "off". */
export function parseUndoSend(raw: string | null): UndoSend {
  const n = raw === null ? Number.NaN : Number(raw);
  return UNDO_SEND_CHOICES.includes(n) ? n : DEFAULTS.undoSend;
}

/** A stored font: family, size in points and colour as one JSON value; anything unreadable is the default. */
export function parseComposeFont(raw: string | null): ComposeFont {
  try {
    const v: unknown = raw === null ? null : JSON.parse(raw);
    const o = (typeof v === "object" && v !== null ? v : {}) as Record<string, unknown>;
    const text = (x: unknown) => (typeof x === "string" ? x : null);
    return {
      family: parseFamily(text(o.family)),
      size: parseSize(o.size === undefined ? null : String(o.size)),
      colour: parseColour(text(o.colour)),
    };
  } catch {
    return DEFAULT_COMPOSE_FONT;
  }
}

/** Reads every preference, falling back to the default for each one that is missing or unknown. */
export function loadPrefs(storage: () => StorageLike): Prefs {
  const theme = read(storage, KEYS.theme);
  const pane = read(storage, KEYS.readingPane);
  const receipts = read(storage, KEYS.readReceipts);
  return {
    theme: theme === "light" || theme === "dark" ? theme : DEFAULTS.theme,
    density: read(storage, KEYS.density) === "comfortable" ? "comfortable" : "compact",
    commandBar: read(storage, KEYS.commandBar) === "simplified" ? "simplified" : "ribbon",
    senderImages: read(storage, KEYS.senderImages) !== "false",
    textLinks: read(storage, KEYS.textLinks) !== "false",
    officeFiles: read(storage, KEYS.officeFiles) === "system" ? "system" : "nomailer",
    conversations: read(storage, KEYS.conversations) !== "false",
    readingPane: pane === "bottom" || pane === "off" ? pane : "right",
    whenFolderOpens: parseWhenOpens(read(storage, KEYS.whenFolderOpens)),
    markReadAfter: parseDelay(read(storage, KEYS.markReadAfter)),
    undoSend: parseUndoSend(read(storage, KEYS.undoSend)),
    readReceipts: receipts === "never" || receipts === "always" ? receipts : "ask",
    receiptsOutside: read(storage, KEYS.receiptsOutside) === "true",
    followUpReminders: read(storage, KEYS.followUpReminders) !== "false",
    textZoom: parseZoom(read(storage, KEYS.textZoom)),
    spellLanguage: SPELL_LANGUAGES.some((l) => l.tag === read(storage, KEYS.spellLanguage))
      ? (read(storage, KEYS.spellLanguage) ?? "")
      : "",
    composeFont: parseComposeFont(read(storage, KEYS.composeFont)),
    replyOwn: read(storage, KEYS.replyOwn) === "true",
    replyFont: parseComposeFont(read(storage, KEYS.replyFont)),
    commentMark: read(storage, KEYS.commentMark) === "true",
    commentName: (read(storage, KEYS.commentName) ?? "").slice(0, 80),
    commentColour: parseCommentColour(read(storage, KEYS.commentColour)),
  };
}

/** The setting "Turn addresses into links" now: the bridge sends it with every message it asks for (card ux-140). */
export function textLinksOn(): boolean {
  return loadPrefs(() => localStorage).textLinks;
}

/** Stores one preference. */
export function savePref<K extends keyof Prefs>(storage: () => StorageLike, key: K, value: Prefs[K]) {
  try {
    const text = typeof value === "object" && value !== null ? JSON.stringify(value) : String(value);
    storage().setItem(KEYS[key], text);
  } catch {
    // The choice then lasts until the app closes.
  }
}

/** The theme to show: the user's choice, or the system's when the choice is "system". */
export function resolveTheme(theme: Theme, systemDark: boolean): "light" | "dark" {
  if (theme === "system") return systemDark ? "dark" : "light";
  return theme;
}

/** Sets the attributes on the root element that app.css reads. */
export function applyPrefs(root: HTMLElement, prefs: Prefs, systemDark: boolean) {
  root.dataset.theme = resolveTheme(prefs.theme, systemDark);
  root.dataset.density = prefs.density;
  root.dataset.commandBar = prefs.commandBar;
  root.dataset.readingPane = prefs.readingPane;
  // The composer's editor reads it (card p4-22); message frames get the zoom in their document.
  root.style?.setProperty("--text-zoom", String(prefs.textZoom / 100));
}

const SYSTEM_DARK = "(prefers-color-scheme: dark)";

/** Reads the preferences again and applies them to the document; returns them. Browser only. */
export function refreshAppearance(): Prefs {
  const prefs = loadPrefs(() => localStorage);
  applyPrefs(document.documentElement, prefs, window.matchMedia(SYSTEM_DARK).matches);
  return prefs;
}

/** Applies the preferences now and again whenever the system theme changes. Browser only. */
export function watchAppearance() {
  refreshAppearance();
  window.matchMedia(SYSTEM_DARK).addEventListener("change", () => refreshAppearance());
}
