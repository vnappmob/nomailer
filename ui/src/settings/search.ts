/**
 * The index behind the search box of the Settings window: every page and the
 * individual settings on it, each with the words a person might type. The
 * pages themselves are in `SettingsApp.svelte`; a test checks that every
 * indexed page is one the window can show.
 */

import { foldText } from "../lib/foldText.ts";

export type SettingsPageId =
  | "accounts"
  | "general"
  | "appearance"
  | "shortcuts"
  | "compose"
  | "signatures"
  | "templates"
  | "auto-replies"
  | "rules"
  | "categories"
  | "calendar"
  | "contacts"
  | "notifications"
  | "privacy"
  | "import"
  | "diagnostics"
  | "about"
  | "outlook";

export interface SearchEntry {
  page: SettingsPageId;
  /** The page title, or the setting's label. */
  title: string;
  /** The page's title for a setting; empty for the page itself. */
  within: string;
  /** Extra words that should find this entry. */
  words: string;
}

const PAGE_TITLE: Record<SettingsPageId, string> = {
  accounts: "Accounts",
  general: "General",
  appearance: "Appearance",
  shortcuts: "Keyboard shortcuts",
  compose: "Compose",
  signatures: "Signatures",
  templates: "Templates",
  "auto-replies": "Automatic replies",
  rules: "Rules",
  categories: "Categories",
  calendar: "Calendar",
  contacts: "Contacts",
  notifications: "Notifications",
  privacy: "Privacy",
  import: "Import data files",
  diagnostics: "Diagnostics",
  about: "About NoMailer",
  outlook: "Moving from Outlook",
};

const page = (id: SettingsPageId, words: string): SearchEntry => ({ page: id, title: PAGE_TITLE[id], within: "", words });
const setting = (id: SettingsPageId, title: string, words = ""): SearchEntry => ({
  page: id,
  title,
  within: PAGE_TITLE[id],
  words,
});

export const INDEX: readonly SearchEntry[] = [
  page("accounts", "mail account server password keychain"),
  setting("accounts", "Add account", "new server login"),
  setting("accounts", "Account name", "rename label"),
  setting("accounts", "Send new messages from", "default account sending from"),
  setting("accounts", "Remove account", "delete"),
  page("general", "notify new mail"),
  setting("general", "Notify about new mail", "notification alert"),
  page("appearance", "look theme"),
  page("shortcuts", "keys hotkeys keyboard shortcuts keybindings cmd ctrl outlook"),
  setting("general", "Undo send", "take back send delay hold message outbox"),
  setting("general", "Spell-check language", "spelling spellcheck dictionary language vietnamese english"),
  setting("general", "Open Office files in", "office word excel powerpoint attachment default app open"),
  setting("appearance", "Theme", "light dark system colour"),
  setting("appearance", "Text size", "zoom font bigger smaller larger reading composer"),
  setting("appearance", "Density", "compact comfortable preview line"),
  setting("appearance", "Toolbar", "ribbon simplified classic command bar toolbar buttons"),
  setting("appearance", "Show messages as conversations", "threads group replies"),
  setting("appearance", "Show sender images in the message list", "avatar initials"),
  setting("appearance", "Turn addresses into links", "link url web email address plain text click hyperlink"),
  page("compose", "new message reply forward font size colour default stationery text style"),
  setting("compose", "Message font", "font family size colour color system font default stationery calibri arial new messages replies forwards"),
  page("signatures", "signature sign-off picture logo replies forwards import outlook"),
  page("templates", "template quick text snippet canned response boilerplate reuse insert trigger"),
  page("auto-replies", "out of office vacation away"),
  page("rules", "filter move flag server rules"),
  page("categories", "tags labels colours colors"),
  setting("general", "Read receipts", "return receipt notification read report mdn"),
  setting("general", "Follow-up reminders", "flag due date remind follow up"),
  setting("general", "Show NoMailer in the menu bar", "tray menu bar notification area system tray icon background keep running close window quit"),
  setting("general", "Show senders, subjects and meeting titles", "tray menu bar privacy hide details screen"),
  page("calendar", "work week hours days week numbers shading"),
  setting("calendar", "Work days", "monday friday weekend working week shaded"),
  setting("calendar", "Work hours", "start end time day shaded business"),
  setting("calendar", "First day of the week", "week start sunday monday saturday"),
  setting("calendar", "Show week numbers", "iso weeks month"),
  page("contacts", "people address book sort order"),
  setting("contacts", "Sort contacts by", "first name last name surname order file as"),
  page("notifications", "alerts new mail folders dock badge"),
  setting("notifications", "Show a notification for new mail", "alert banner"),
  setting("notifications", "Folders that notify", "per folder inbox junk account"),
  setting("notifications", "Show the unread count on the Dock icon", "dock badge number app icon"),
  page("privacy", "tracking pictures images"),
  setting("privacy", "Remote pictures in messages", "images block ask always show download tracking"),
  setting("privacy", "Trusted for pictures", "allowed safe senders domains list trust"),
  page("import", "pst outlook data file migrate"),
  page("diagnostics", "problem report log support help"),
  setting("diagnostics", "Support contact", "support help report email address helpdesk"),
  setting("diagnostics", "Report a problem", "support help report bug send"),
  setting("diagnostics", "Problem report", "save log bug"),
  page("about", "version licence open source"),
  setting("about", "Open-source Licences", "third-party notices"),
  page("outlook", "advanced admin it pst import migrate migration move moving switch change from outlook data file signature rules density reading pane"),
];

/**
 * The entries that match every word of `query`, best first: a title that
 * starts with the query, then other title matches, then matches in the extra
 * words. An empty query matches nothing.
 */
export function searchSettings(query: string, index: readonly SearchEntry[] = INDEX): SearchEntry[] {
  const words = foldText(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const scored: { entry: SearchEntry; score: number; order: number }[] = [];
  index.forEach((entry, order) => {
    const title = foldText(`${entry.title} ${entry.within}`);
    const all = `${title} ${foldText(entry.words)}`;
    if (!words.every((w) => all.includes(w))) return;
    let score = 0;
    if (foldText(entry.title).startsWith(words[0] ?? "")) score += 4;
    if (words.every((w) => title.includes(w))) score += 2;
    if (entry.within === "") score += 1;
    scored.push({ entry, score, order });
  });
  scored.sort((a, b) => b.score - a.score || a.order - b.order);
  return scored.map((s) => s.entry);
}
