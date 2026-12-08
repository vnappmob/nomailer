// What the Calendar and Contacts side lists say about accounts that offer no
// calendars or address books (card ux-113, approved screens quiet-cal and
// quiet-contacts). The sentences are no longer printed in the list: they sit
// behind the info button at the foot of the pane, and the "Create…" row
// carries its own sentence as a tooltip and an accessible description.
import type { EmptyKind } from "./davEmpty";

/** One account and what to say about it. */
export interface PaneNote {
  accountId: number;
  /** Shown in bold before `text`. */
  name: string;
  /** "has no calendars on its server. It can't create one here." */
  text: string;
  /** The account is not shown in the list at all (it has no group). */
  hidden: boolean;
}

export interface PaneNotes {
  notes: PaneNote[];
  /** The ⓘ takes the accent colour while an account is hidden from the list. */
  accent: boolean;
  /** The accessible name of the ⓘ: "About calendars: 2 accounts have none". */
  label: string;
}

function plural(kind: EmptyKind): string {
  return kind === "calendar" ? "calendars" : "address books";
}

/**
 * The notes of a pane. `hidden` are the accounts without a group (their
 * server offers none and cannot create one); `empty` are accounts shown with
 * a Create row because their server has none yet. Both lists are in the
 * pane's order. Errors and progress are not notes: they stay in the list.
 */
export function paneNotes(
  kind: EmptyKind,
  input: {
    hidden: readonly { id: number; name: string }[];
    empty: readonly { id: number; name: string; host: string }[];
  },
): PaneNotes {
  const what = plural(kind);
  const notes: PaneNote[] = [
    ...input.empty.map((a) => ({
      accountId: a.id,
      name: a.name,
      text: `has no ${what} on ${a.host} yet.`,
      hidden: false,
    })),
    ...input.hidden.map((a) => ({
      accountId: a.id,
      name: a.name,
      text: `has no ${what} on its server. It can't create one here.`,
      hidden: true,
    })),
  ];
  const n = notes.length;
  return {
    notes,
    accent: input.hidden.length > 0,
    label: `About ${what}: ${n} ${n === 1 ? "account has" : "accounts have"} none`,
  };
}

/** The sentence of a Create row: its tooltip and description. */
export function createRowText(kind: EmptyKind, host: string): string {
  return `No ${plural(kind)} on ${host} yet.`;
}
