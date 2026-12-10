import type { MenuItem } from "./ContextMenu.svelte";
import type { IconName } from "./Icon.svelte";

// The menu of the arrow on the primary command-bar button (card ux-120,
// "Command bar" in docs/06-design-system.md): one builder for Mail, Calendar
// and Contacts. The open module's items come first, then the other modules'
// items in rail order, then Message from template…. Pure: the app passes in
// what can be used and runs the chosen item.

export type NewModule = "mail" | "calendar" | "contacts";
export type NewKind = "message" | "event" | "meeting" | "contact" | "contactGroup" | "template";

/** What the user can create; each false dims the items that need it. */
export interface NewAvailability {
  /** A mail account exists (New message, Message from template…). */
  mail: boolean;
  /** A calendar the user can change exists (New event, New meeting). */
  calendar: boolean;
  /** An address book the user can change exists (New contact). */
  book: boolean;
  /** Contacts only: the open address book takes a new group; false when it is read only or Directory is open. */
  group?: boolean;
}

/** The short reason on the right of a dimmed item and the full one in its tooltip (#mail-newmenu-states). */
export const NEW_REASONS = {
  calendar: { note: "No calendar", title: "No calendar can be changed. Add an account with calendars in Settings › Accounts." },
  mail: { note: "No mail account", title: "Add a mail account to write messages." },
  book: { note: "No address book", title: "No address book can be changed." },
  group: { note: "Read only", title: "The open address book is read only." },
} as const;

const LABEL: Record<NewKind, string> = {
  message: "New message",
  event: "New event",
  meeting: "New meeting",
  contact: "New contact",
  contactGroup: "New contact group",
  template: "Message from template…",
};

const ICON: Record<NewKind, IconName> = {
  message: "mail",
  event: "calendarAdd",
  meeting: "meeting",
  contact: "user",
  contactGroup: "contacts",
  template: "template",
};

/** Each module's own items, in rail order of the modules; New contact group only in Contacts (as Outlook's People). */
const OWN: Record<NewModule, NewKind[]> = {
  mail: ["message"],
  calendar: ["event", "meeting"],
  contacts: ["contact", "contactGroup"],
};
const RAIL: NewModule[] = ["mail", "calendar", "contacts"];

/** The kinds of the menu in order, with the index where each group starts. */
export function newMenuKinds(module: NewModule): NewKind[][] {
  const own = OWN[module];
  const others = RAIL.filter((m) => m !== module).flatMap((m) => OWN[m].filter((k) => k !== "contactGroup"));
  return [own, others, ["template"]];
}

/** Why `kind` cannot be used, or null when it can. */
export function newReason(kind: NewKind, can: NewAvailability): (typeof NEW_REASONS)[keyof typeof NEW_REASONS] | null {
  switch (kind) {
    case "message":
    case "template":
      return can.mail ? null : NEW_REASONS.mail;
    case "event":
    case "meeting":
      return can.calendar ? null : NEW_REASONS.calendar;
    case "contact":
      return can.book ? null : NEW_REASONS.book;
    case "contactGroup":
      if (!can.book) return NEW_REASONS.book;
      return can.group === false ? NEW_REASONS.group : null;
  }
}

/** The kind ⌘N (Ctrl+N) runs in the module: its first item. */
export function firstNewKind(module: NewModule): NewKind {
  return OWN[module][0]!;
}

/**
 * The menu items. `hint` is the shortcut shown on the first item (⌘N).
 * `run` is called with the kind after the caller closed the menu.
 */
export function newMenuItems(module: NewModule, can: NewAvailability, hint: string, run: (kind: NewKind) => void): MenuItem[] {
  const items: MenuItem[] = [];
  newMenuKinds(module).forEach((group, g) => {
    group.forEach((kind, i) => {
      const why = newReason(kind, can);
      items.push({
        label: LABEL[kind],
        icon: ICON[kind],
        ...(g === 0 && i === 0 ? { hint } : {}),
        ...(why ? { disabled: true, note: why.note, title: why.title } : {}),
        ...(g > 0 && i === 0 ? { separator: true } : {}),
        onselect: () => run(kind),
      });
    });
  });
  return items;
}

/** The arrow is dimmed only when every item is. */
export function newMenuUsable(module: NewModule, can: NewAvailability): boolean {
  return newMenuKinds(module).some((group) => group.some((kind) => newReason(kind, can) === null));
}
