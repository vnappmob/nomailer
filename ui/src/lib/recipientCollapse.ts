/**
 * How many addresses of a long recipient field the message header shows
 * (card ux-52; rule in "Message header" in docs/06-design-system.md).
 */

/** A field of more addresses than this is collapsed. */
export const COLLAPSE_ABOVE = 8;
/** Addresses shown while a long field is collapsed. */
export const SHOWN_COLLAPSED = 5;

export interface RecipientView<T> {
  /** The addresses to show now. */
  shown: T[];
  /** How many are hidden; 0 when the field is whole. */
  hidden: number;
  /** Whether the field is long enough to offer collapsing at all. */
  collapsible: boolean;
}

/** The part of `list` to show, given whether the user expanded the field. */
export function recipientView<T>(list: T[], expanded: boolean): RecipientView<T> {
  const collapsible = list.length > COLLAPSE_ABOVE;
  if (!collapsible || expanded) return { shown: list, hidden: 0, collapsible };
  return { shown: list.slice(0, SHOWN_COLLAPSED), hidden: list.length - SHOWN_COLLAPSED, collapsible };
}
