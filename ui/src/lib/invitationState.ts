import type { Invitation, InvitationField } from "../bridge";

/**
 * What the invitation card shows for a message (card ux-84; approved
 * screens `mail-invitation-update`, `mail-invitation-update-applied`,
 * `mail-invitation-update-old` and `mail-invitation-cancelled`). The card
 * branches on the shell's comparison with the stored event, never on the
 * protocol (invariant 5); nothing is applied until the user presses a
 * button (invariant 7).
 */
export type CardState =
  /** A `REQUEST` not in the calendar, or the version the calendar holds. */
  | "invitation"
  /** A later version of a meeting in the calendar, not applied yet. */
  | "update"
  /** An earlier version than the calendar's (an update or a cancellation). */
  | "older"
  /** A `CANCEL` of a meeting still in the calendar. */
  | "cancelled"
  /** A `CANCEL` of a meeting the calendar does not hold. */
  | "cancelled-absent"
  /** A `CANCEL` the shell will not let change the stored meeting. */
  | "cancelled-locked"
  /** Any other method: nothing to answer. */
  | "other";

export function cardState(i: Invitation): CardState {
  const stored = i.eventId !== null && i.eventId !== undefined;
  if (i.method === "REQUEST") {
    if (stored && i.freshness === "newer") return "update";
    if (stored && i.freshness === "older") return "older";
    return "invitation";
  }
  if (i.method === "CANCEL") {
    if (!stored) return "cancelled-absent";
    if (i.freshness === "older") return "older";
    if (!i.freshness) return "cancelled-locked";
    return "cancelled";
  }
  return "other";
}

/** The card's name for screen readers. */
export function cardLabel(state: CardState): string {
  switch (state) {
    case "update":
      return "Meeting update, not in your calendar yet";
    case "cancelled":
    case "cancelled-absent":
    case "cancelled-locked":
      return "Meeting cancellation";
    default:
      return "Meeting invitation";
  }
}

/** The label beside the title: the message changes or cancels a meeting. */
export function tagOf(i: Invitation, state: CardState): "Updated" | "Cancelled" | null {
  if (i.method === "CANCEL") return "Cancelled";
  if (state === "update" || ((i.sequence ?? 0) > 0 && i.eventId !== null)) return "Updated";
  return null;
}

export const STATUS: Record<string, string> = {
  accepted: "Accepted",
  tentative: "Tentatively accepted",
  declined: "Declined",
};

/** The answer the calendar holds, or null when the user has not answered. */
export function answerOf(i: Invitation): string | null {
  return i.myStatus && i.myStatus !== "needs-action" ? i.myStatus : null;
}

const organizerOf = (i: Invitation) => i.organizer || "the organiser";

export interface FormatOptions {
  locale?: string;
  /** IANA zone; the viewer's when absent. */
  timeZone?: string;
}

/** "Fri 27 Nov · 15:00–16:00", or "Fri 27 Nov · all day"; no year. */
export function shortWhen(start: number | null, end: number | null, allDay: boolean, o: FormatOptions = {}): string {
  if (start === null) return "";
  const s = new Date(start);
  const day = s.toLocaleDateString(o.locale, { weekday: "short", day: "numeric", month: "short", timeZone: o.timeZone }).replace(",", "");
  if (allDay) return `${day} · all day`;
  const t = (d: Date) => d.toLocaleTimeString(o.locale, { hour: "2-digit", minute: "2-digit", timeZone: o.timeZone });
  return `${day} · ${t(s)}–${t(new Date(end ?? start))}`;
}

export interface ChangeRow {
  label: string;
  /** Struck through; null for a change shown in words only. */
  old: string | null;
  new: string;
  /** What a screen reader says for the row. */
  spoken: string;
}

const LABELS: Record<InvitationField, string> = {
  when: "When",
  where: "Where",
  title: "Title",
  repeats: "Repeats",
  description: "Description",
};

/** The rows of "What changed": the old value struck through, the new one. */
export function changeRows(i: Invitation, o: FormatOptions = {}): ChangeRow[] {
  const p = i.previous;
  if (!p) return [];
  const none = "(none)";
  return (i.changes ?? []).map((field) => {
    const label = LABELS[field];
    let before: string | null;
    let after: string;
    switch (field) {
      case "when":
        before = shortWhen(p.start, p.end, p.allDay, o);
        after = shortWhen(i.start, i.end, i.allDay, o);
        break;
      case "where":
        before = p.location || none;
        after = i.location || none;
        break;
      case "title":
        before = p.title || "(No title)";
        after = i.title || "(No title)";
        break;
      case "repeats":
        if (p.recurring && i.recurring) {
          before = null;
          after = "The repeat pattern changed";
        } else {
          before = p.recurring ? "Repeats" : "Does not repeat";
          after = i.recurring ? "Repeats" : "Does not repeat";
        }
        break;
      case "description":
        before = null;
        after = "Description changed";
        break;
    }
    const spoken = before === null ? `${label}: ${after}` : `${label}: changed from ${before} to ${after}`;
    return { label, old: before, new: after, spoken };
  });
}

/** The pill of each state. `tone` picks the design system's pill colour. */
export function pillOf(i: Invitation, state: CardState): { text: string; tone: "warn" | "ok" | "neutral" | "err" } | null {
  const answer = answerOf(i);
  switch (state) {
    case "update":
      return { text: `Updated by ${organizerOf(i)} · not in your calendar yet`, tone: "warn" };
    case "older":
      return {
        text:
          i.method === "CANCEL"
            ? "This cancellation is older than the one in your calendar"
            : "This update is older than the one in your calendar",
        tone: "neutral",
      };
    case "cancelled":
      return { text: `Cancelled by ${organizerOf(i)} · still in your calendar`, tone: "err" };
    case "invitation":
      return i.eventId !== null
        ? { text: `In your calendar${answer ? ` · ${STATUS[answer] ?? answer}` : ""}`, tone: "ok" }
        : { text: "Not in your calendar yet", tone: "warn" };
    default:
      return null;
  }
}

/** The hint under the buttons of an update not applied yet. */
export function updateHint(i: Invitation): string {
  const org = organizerOf(i);
  const answer = answerOf(i);
  const lead = (i.changes ?? []).length === 0 ? `${org} sent an update with no visible changes. ` : "";
  if (!answer) return `${lead}Update calendar keeps it unanswered and sends nothing to ${org}.`;
  return `${lead}Your answer: ${STATUS[answer] ?? answer}. Update calendar keeps it and sends nothing to ${org}. Choose another answer to change it; ${org} is told.`;
}

/** The line shown once, in this view, after the update was applied. */
export function appliedLine(i: Invitation, at: Date, o: FormatOptions = {}): string {
  const time = at.toLocaleTimeString(o.locale, { hour: "2-digit", minute: "2-digit", timeZone: o.timeZone });
  return `Calendar updated to this version at ${time}. Nothing was sent to ${organizerOf(i)}.`;
}

/** The hint of an older message: the version the calendar holds. */
export function olderHint(i: Invitation, o: FormatOptions = {}): string {
  const p = i.previous;
  const answer = answerOf(i);
  const version = p ? [shortWhen(p.start, p.end, p.allDay, o), p.location].filter(Boolean).join(", ") : "";
  const has = version ? `Your calendar has a later version: ${version}.` : "Your calendar has a later version.";
  return answer ? `${has} You answered ${STATUS[answer] ?? answer}.` : has;
}

/** The main button of a cancellation. */
export function removeLabel(i: Invitation): string {
  return i.recurrenceId ? "Remove this occurrence" : "Remove from calendar";
}

/** The hint of a cancellation still in the calendar. */
export function cancelHint(i: Invitation): string {
  return `Removing it sends nothing to ${organizerOf(i)}. The meeting stays in your calendar until you remove it.`;
}
