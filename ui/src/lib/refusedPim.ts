/**
 * Calendar and contacts changes the server refused (card ux-87): the words
 * of the module notices, the invitation card's line and where the status
 * bar's "changes not saved" leads. Approved mockups `cal-changes-refused`,
 * `contacts-changes-refused`, `mail-changes-refused-menu` and
 * `mail-invitation-answer-refused`; "Refused calendar and contacts changes
 * (card ux-87)" in docs/06-design-system.md.
 */
import type { RefusedPimChange } from "../bridge/types";

export type RefusedModule = "calendar" | "contacts";

/** Where a refused change is shown: answers and calendars count in Calendar. */
export function moduleOf(r: Pick<RefusedPimChange, "item">): RefusedModule {
  return r.item === "event" || r.item === "calendar" ? "calendar" : "contacts";
}

const ANSWERS: Record<string, string> = {
  accept: "Accept invitation",
  tentative: "Tentatively accept invitation",
  decline: "Decline invitation",
};

const VERBS: Record<string, string> = {
  create: "Create",
  save: "Save",
  move: "Move",
  delete: "Delete",
};

const NOUNS: Record<RefusedPimChange["item"], string> = {
  event: "event",
  contact: "contact",
  group: "contact group",
  calendar: "calendar",
  addressBook: "address book",
};

/** An answer to an invitation. */
export function isAnswer(r: Pick<RefusedPimChange, "action">): boolean {
  return r.action in ANSWERS;
}

/** The bold action of a line: "Accept invitation", "Save event", "Change calendar colour". */
export function actionLabel(r: Pick<RefusedPimChange, "action" | "item">): string {
  const answer = ANSWERS[r.action];
  if (answer !== undefined) return answer;
  if (r.action === "colour") return "Change calendar colour";
  if (r.action === "share") return `Share ${NOUNS[r.item]}`;
  return `${VERBS[r.action] ?? "Change"} ${NOUNS[r.item]}`;
}

const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** "Fri 27 Nov" from a local `YYYY-MM-DD…`; null when it cannot be read. */
export function dayLabel(start: string | null): string | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(start ?? "");
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  if (Number.isNaN(d.getTime())) return null;
  return `${DAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}`;
}

/** The item of a line: an event's title and day, a contact's name, a collection's name. */
export function itemLabel(r: Pick<RefusedPimChange, "item" | "title" | "start">): string {
  const title = r.title.trim() || (r.item === "event" ? "(no title)" : "(no name)");
  const day = r.item === "event" ? dayLabel(r.start) : null;
  return day ? `${title}, ${day}` : title;
}

/** Who was not told of a refused answer. */
function organizerOf(r: Pick<RefusedPimChange, "organizer">): string {
  return r.organizer?.trim() || "The organizer";
}

/** The reason under a line, written by the app from the class; never the server's text. */
export function reasonText(r: Pick<RefusedPimChange, "action" | "item" | "reason" | "organizer">): string {
  const collection = moduleOf(r) === "calendar" ? "calendar" : "address book";
  if (isAnswer(r)) {
    const who = organizerOf(r);
    if (r.reason === "permission") return `You don't have permission to change this calendar, so ${who} was not told; answer again from the invitation or the event.`;
    return `The server refused your answer. ${who} was not told; answer again from the invitation or the event.`;
  }
  let text: string;
  switch (r.reason) {
    case "permission":
      text = `You don't have permission to change this ${collection}.`;
      if (r.action === "delete" && !(r.item === "calendar" || r.item === "addressBook")) text += ` The ${NOUNS[r.item]} is back.`;
      else if ((r.action === "save" || r.action === "move") && !(r.item === "calendar" || r.item === "addressBook")) text += ` Open the ${NOUNS[r.item]} to see what is saved.`;
      break;
    case "changed":
      text = "It was changed on the server at the same time. Open it to see the saved version, then make your change again.";
      break;
    case "gone":
      text = "It was deleted on the server.";
      break;
    case "full":
      text = "The account is full.";
      break;
    default:
      text = "The server refused the change.";
  }
  if (r.action === "create") text += " Create it again to keep it.";
  return text;
}

/** Open is offered only while the item is still on the server, never for a collection change. */
export function canOpen(r: Pick<RefusedPimChange, "open" | "item" | "objectId">): boolean {
  return r.open && r.objectId !== null && r.item !== "calendar" && r.item !== "addressBook";
}

/** The first sentence of a module's notice, bold in the page. */
export function noticeTitle(count: number): string {
  return count === 1 ? "1 change could not be saved." : `${count} changes could not be saved.`;
}

/** The rest of a module's notice. */
export function noticeText(count: number, module: RefusedModule): string {
  const what = module === "calendar" ? "the calendar shows" : "the list shows";
  return count === 1
    ? `It is undone, so ${what} what the server has.`
    : `Each one is undone, so ${what} what the server has. Open an item to make the change again.`;
}

/**
 * The newest refused answer to a meeting, by its `uid` or its stored event:
 * the invitation card and the event popover show it.
 */
export function answerFor(
  list: RefusedPimChange[],
  match: { uid?: string | null; eventId?: number | null },
): RefusedPimChange | null {
  const hits = list.filter(
    (r) =>
      r.item === "event" &&
      isAnswer(r) &&
      ((match.uid != null && match.uid !== "" && r.uid === match.uid) || (match.eventId != null && r.objectId === match.eventId)),
  );
  return hits.reduce<RefusedPimChange | null>((a, b) => (a === null || b.at > a.at || (b.at === a.at && b.id > a.id) ? b : a), null);
}

const ANSWER_WORDS: Record<string, string> = { accept: "Accept", tentative: "Tentative", decline: "Decline" };

/** The invitation card's red line: the bold head and the rest. */
export function invitationLine(r: Pick<RefusedPimChange, "action" | "reason" | "organizer">): { head: string; text: string } {
  const who = organizerOf(r);
  const head = `Your answer (${ANSWER_WORDS[r.action] ?? "Accept"}) was not saved.`;
  const text =
    r.reason === "permission"
      ? `You don't have permission to change this calendar, so ${who} was not told. Choose an answer again.`
      : `The server refused it, so ${who} was not told. Choose an answer again.`;
  return { head, text };
}

/** Refused changes of each module, the counts the status bar menu shows. */
export function countsByModule(list: Pick<RefusedPimChange, "item">[], mail: number): { module: "mail" | RefusedModule; count: number }[] {
  const calendar = list.filter((r) => moduleOf(r) === "calendar").length;
  const contacts = list.length - calendar;
  return (
    [
      { module: "mail", count: mail },
      { module: "calendar", count: calendar },
      { module: "contacts", count: contacts },
    ] as { module: "mail" | RefusedModule; count: number }[]
  ).filter((m) => m.count > 0);
}

export type UnsavedTarget = { kind: "focus"; module: "mail" | RefusedModule } | { kind: "menu"; modules: { module: "mail" | RefusedModule; count: number }[] } | { kind: "none" };

/**
 * Where a click on "n changes not saved" leads: the open module's notice
 * when every refused change is there, another module's when they are all
 * in it, otherwise a menu with the open module first.
 */
export function unsavedTarget(counts: { module: "mail" | RefusedModule; count: number }[], open: "mail" | RefusedModule): UnsavedTarget {
  if (counts.length === 0) return { kind: "none" };
  const only = counts.length === 1 ? counts[0] : undefined;
  if (only) return { kind: "focus", module: only.module };
  const first = counts.filter((c) => c.module === open);
  return { kind: "menu", modules: [...first, ...counts.filter((c) => c.module !== open)] };
}

/** Whether more than one account has calendars or contacts, so each line names its account. */
export function showsAccount(accounts: number): boolean {
  return accounts > 1;
}
