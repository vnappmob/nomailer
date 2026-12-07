/**
 * The calendar part of the bridge (P3). Ids are local ids; date-times in
 * events are local to the event's own zone (`YYYY-MM-DDTHH:MM:SS`), instants
 * are milliseconds since the Unix epoch. Queries read the local store only;
 * changes are queued by the core and return at once (invariants 1 and 2).
 */

export interface CalendarInfo {
  id: number;
  name: string;
  isDefault: boolean;
  /** The server's visibility; the UI may hide more per installation. */
  isVisible: boolean;
  mayWrite: boolean;
  mayDelete: boolean;
  /** `#rrggbb`, the user's choice or the server's; null when neither set one. */
  color: string | null;
  /** The chosen colour is not on the server yet. */
  colorPending: boolean;
  /**
   * The account's server sends meeting invitations for calendar writes, or
   * its paired mail account sends them as mail (card p5-15).
   */
  canSchedule?: boolean;
  /** Invitations from this calendar are sent as mail from this address (card p5-15). */
  sendsFrom?: SendsFrom | null;
  /** Invitations can't be sent from this calendar: no mail account for this address. */
  noMailFor?: string | null;
  /** The user may share the calendar (cards p4-16, p4-17). */
  canShare?: boolean;
  /** The user created it and the server has not confirmed it yet (card ux-80): "Creating…". */
  creating?: boolean;
  /** Its create waits for the network (card ux-80): "Waiting to create … on <host>". */
  waiting?: boolean;
}

/** The mail account that sends a calendar's invitations (card p5-15). */
export interface SendsFrom {
  /** The sending address: the organizer's. */
  email: string;
  /** The mail account's name. */
  account: string;
}

export interface Occurrence {
  eventId: number;
  /** Null for an event that does not repeat. */
  recurrenceId: string | null;
  start: number;
  end: number;
  allDay: boolean;
  title: string;
  location: string | null;
  calendarIds: number[];
  recurring: boolean;
  /** The user's participation status, when the user is a participant. */
  myStatus: string | null;
  status: string | null;
  /** Waiting to be sent to the server. */
  pending: boolean;
  /** Category names (card p4-23); the event takes the colour of the first one in the master list. */
  categories?: string[];
  /** How the event shows in free/busy (card p4-21); absent reads as busy. */
  showAs?: ShowAs;
  /** `privacy` is private or secret (card p4-21). */
  private?: boolean;
  /** A private event in another user's shared calendar, shown as "Private appointment". */
  masked?: boolean;
}

/** Show as (card p4-21, D44): Free and Busy are `freeBusyStatus`; Tentative is busy with status tentative. */
export type ShowAs = "free" | "tentative" | "busy";

export interface Repeat {
  /** `daily`, `weekly`, `monthly` or `yearly`. */
  frequency: string;
  interval: number;
  /** `mo` … `su`, for weekly rules. */
  byDay: string[];
  /** Last day, `YYYY-MM-DD`. */
  until: string | null;
  count: number | null;
}

export interface EventParticipant {
  name: string | null;
  email: string | null;
  roles: string[];
  status: string;
}

/** An attendee as the editor shows it (not the organizer, not resources). */
export interface EventAttendee {
  email: string;
  name: string | null;
  /** `needs-action`, `accepted`, `tentative`, `declined`, … */
  status: string;
  role: "required" | "optional";
  /** `location` or `resource` for a room or resource (card p4-21); absent or `individual` for a person. */
  kind?: string;
}

/** An attendee as the editor saves it. */
export interface AttendeeInput {
  email: string;
  name: string | null;
  /** `location` or `resource` for a room or resource booked from the directory (card p4-21). */
  kind?: string | null;
}

export interface CalendarEvent {
  eventId: number;
  recurrenceId: string | null;
  calendarIds: number[];
  title: string;
  description: string | null;
  location: string | null;
  start: string;
  end: string;
  timeZone: string | null;
  allDay: boolean;
  recurring: boolean;
  repeat: Repeat | null;
  /** The pattern has parts the editor cannot show; it is kept unless replaced. */
  repeatCustom: boolean;
  reminderMinutes: number | null;
  /** Category names (card p4-23). */
  categories?: string[];
  participants: EventParticipant[];
  organizer: string | null;
  myStatus: string | null;
  mayWrite: boolean;
  mayDelete: boolean;
  /** Absent where the shell does not schedule meetings (the web client). */
  attendees?: EventAttendee[];
  /** The user organizes the event, or it has no other participant. */
  isOrganizer?: boolean;
  /** Saving may send invitations, updates and cancellations. */
  canNotify?: boolean;
  /** Invitations are sent as mail from this address (card p5-15). */
  sendsFrom?: SendsFrom | null;
  /** Invitations can't be sent: no mail account for this organizer address. */
  noMailFor?: string | null;
  /** Someone else invited the user, who may answer from the calendar. */
  canRespond?: boolean;
  /** An answer can't be sent: no mail account for this address; it is saved in the calendar only. */
  noReplyFor?: string | null;
  /** Card p4-21; absent reads as busy and not private. */
  showAs?: ShowAs;
  private?: boolean;
  /** A private event in another user's shared calendar: only its time, read-only. */
  masked?: boolean;
  /** Files attached to the series (card p4-22); absent reads as none. */
  attachments?: EventAttachment[];
  /** The account can hold event attachments. */
  canAttach?: boolean;
  /** The largest file the editor attaches, in bytes. */
  maxAttachment?: number;
}

/** A file attached to an event (card p4-22). */
export interface EventAttachment {
  key: string;
  name: string;
  contentType: string;
  size: number | null;
  /** Waits for upload. */
  pending: boolean;
}

/** A file picked in the event editor, sent with its fields. */
export interface NewEventFile {
  name: string;
  contentType: string;
  /** The bytes in base64. */
  dataBase64: string;
}

export interface EventInput {
  title: string;
  description: string | null;
  location: string | null;
  start: string;
  end: string;
  timeZone: string | null;
  allDay: boolean;
  repeatChanged: boolean;
  repeat: Repeat | null;
  reminderChanged: boolean;
  reminderMinutes: number | null;
  /** The attendees other than the organizer; absent or null keeps them. */
  attendees?: AttendeeInput[] | null;
  /** The category names; absent or null keeps them. */
  categories?: string[] | null;
  /** Absent or null keeps them (card p4-21). */
  showAs?: ShowAs | null;
  private?: boolean | null;
  /** The attachments kept (by key) and the new files; absent or null keeps them (card p4-22). */
  attachments?: { keep: string[]; add: NewEventFile[] } | null;
}

/** Which events of a series a change applies to. */
export type Scope = "series" | "occurrence" | "following";

export interface Invitation {
  /** `REQUEST`, `CANCEL`, … */
  method: string;
  title: string;
  start: number | null;
  end: number | null;
  allDay: boolean;
  recurring: boolean;
  location: string | null;
  organizer: string | null;
  attendees: number;
  canRespond: boolean;
  /** The stored event with the same identifier. */
  eventId: number | null;
  myStatus: string | null;
  /**
   * How the message compares with the stored event (card ux-84); null when
   * nothing is stored, the message may not change it, or it invites to one
   * occurrence. Absent from shells that predate it.
   */
  freshness?: InvitationFreshness | null;
  /** Visible fields that differ from the stored event, in the card's order. */
  changes?: InvitationField[];
  /** The stored version compared with: the old values of `changes`. */
  previous?: InvitationVersion | null;
  /** The occurrence a message about one occurrence of a series names. */
  recurrenceId?: string | null;
  /** The message's `SEQUENCE`; above 0 for an organizer's update. */
  sequence?: number;
  /** The meeting's `uid`, to find a refused answer to it (card ux-87). */
  uid?: string | null;
  /** The account whose calendar holds the meeting, where a refused answer is listed (card ux-90). */
  accountId?: number;
}

export type InvitationFreshness = "newer" | "same" | "older";
export type InvitationField = "when" | "where" | "title" | "repeats" | "description";

/** A version of a meeting as the invitation card shows it. */
export interface InvitationVersion {
  start: number | null;
  end: number | null;
  allDay: boolean;
  recurring: boolean;
  location: string | null;
  title: string;
  /** The first occurrence's recurrence id, to show it in the calendar. */
  firstRecurrenceId: string | null;
}

/**
 * `update` applies an organizer's update to the calendar and keeps the
 * answer; `remove` takes a cancelled meeting (or its cancelled occurrence)
 * out. Neither sends anything (card ux-84).
 */
export type InvitationResponse = "accepted" | "tentative" | "declined" | "update" | "remove";

export interface RespondResult {
  /** A reply to the organizer was queued; it is sent at once when online. */
  replyQueued: boolean;
}

/** An answer to a meeting from the calendar. */
export type EventResponse = "accepted" | "tentative" | "declined";

export interface EventRespondResult {
  /** A reply to the organizer was queued; it is sent at once when online. */
  replyQueued: boolean;
  /** No reply was sent: no mail account for this address. */
  noReplyFor: string | null;
}

/** One busy period; instants in milliseconds since the Unix epoch. */
export interface BusyPeriod {
  start: number;
  end: number;
  /** `confirmed`, `tentative` or `unavailable` (out of office). */
  status: string;
}

/** Free/busy of one address. */
export interface Availability {
  email: string;
  /** False when the server cannot tell (unknown person, closed directory, offline). */
  available: boolean;
  busy: BusyPeriod[];
}

/** An alert that has come due (P3). Times are milliseconds since the Unix epoch. */
export interface Reminder {
  accountId: number;
  eventId: number;
  recurrenceId: string | null;
  alert: string;
  /** When the alert was due. */
  fireAt: number;
  start: number;
  end: number;
  allDay: boolean;
  title: string;
  location: string | null;
  calendar: string | null;
  /** `followUp` for the reminder of a flagged message (card p4-23); its `title` is the subject. */
  kind?: "followUp";
  emailId?: number;
  /** The message's sender, for a follow-up. */
  sender?: string;
  /** The follow-up's due date, `YYYY-MM-DD`. */
  due?: string | null;
}

/** Names one alert; `until` is for a snooze. `emailId` names a follow-up reminder instead. */
export interface ReminderRef {
  eventId: number;
  recurrenceId: string | null;
  alert: string;
  fireAt: number;
  until?: number;
  emailId?: number;
}

export interface RemindersBridge {
  /**
   * True where the page shows reminders itself, in a panel, while it is open
   * (the web client); the shell then has no Reminders window of its own.
   */
  inPage?: boolean;
  /** In-page reminders: calls the handler when `show()` asks the panel to open. */
  onShow?(handler: () => void): Promise<() => void>;
  /** The alerts that are due now, oldest first. Reads the local store only. */
  list(): Promise<Reminder[]>;
  /** They do not show again unless the event changes. */
  dismiss(items: ReminderRef[]): Promise<void>;
  /** Each item's `until` is when it shows again. */
  snooze(items: ReminderRef[]): Promise<void>;
  /** Shows the event in the main window. */
  openItem(item: ReminderRef): Promise<void>;
  /** Opens the Reminders window; resolves with how many alerts are due. */
  show(): Promise<number>;
  /** Calls the handler when the due alerts may have changed. */
  onChanged(handler: () => void): Promise<() => void>;
  /** Calls the handler when the Reminders window asks to show an event, or the message of a follow-up (`emailId`). */
  onOpenItem(handler: (eventId: number, recurrenceId: string | null, emailId?: number) => void): Promise<() => void>;
}

export interface CalendarBridge {
  /** False where the shell has no calendar yet (the web client). */
  available: boolean;
  listCalendars(accountId: number): Promise<CalendarInfo[]>;
  /** Sets a calendar's colour (`#rrggbb`); it shows at once and is sent to the server by the queue. */
  setCalendarColor(calendarId: number, color: string): Promise<void>;
  reminders: RemindersBridge;
  /** Occurrences overlapping `[from, until)` (seconds); `zone` is the viewer's IANA zone. */
  listOccurrences(accountId: number, from: number, until: number, zone: string): Promise<Occurrence[]>;
  loadEvent(eventId: number, recurrenceId: string | null): Promise<CalendarEvent>;
  /** `notify` sends invitations to the attendees (meetings the user organizes). */
  createEvent(accountId: number, calendarId: number, fields: EventInput, notify?: boolean): Promise<number>;
  updateEvent(
    eventId: number,
    recurrenceId: string | null,
    scope: Scope,
    fields: EventInput,
    calendarId: number | null,
    notify?: boolean,
  ): Promise<void>;
  /** Moves by a number of seconds; one occurrence of a series moves alone. */
  moveEvent(eventId: number, recurrenceId: string | null, deltaSeconds: number, notify?: boolean): Promise<void>;
  /** `notify` cancels the meeting for its attendees. */
  deleteEvent(eventId: number, recurrenceId: string | null, scope: Scope, notify?: boolean): Promise<void>;
  /** The invitation in an opened message, or null. Writes nothing (invariant 7). */
  loadInvitation(emailId: number, zone: string): Promise<Invitation | null>;
  /** Saves the answer in the calendar and, where there is an organizer, queues the reply. */
  respondInvitation(emailId: number, response: InvitationResponse): Promise<RespondResult>;
  /**
   * Answers a meeting in the calendar that someone else organizes: saves
   * the user's status and, where a mail account can, queues the reply.
   * Absent where the shell does not offer it (the web client).
   */
  respondEvent?(eventId: number, response: EventResponse): Promise<EventRespondResult>;
  /** False where the shell cannot send replies, proposals or look up free/busy. */
  scheduling: boolean;
  /** Proposes a new time for the invitation in a message (milliseconds since the Unix epoch). */
  proposeTime(emailId: number, start: number, end: number): Promise<void>;
  /**
   * Free/busy of `addresses` in `[from, until)` (seconds). The user's own
   * addresses come from the local store, without `excludeEventId` (the
   * event being edited); others are a read from the server.
   */
  lookupAvailability(
    accountId: number,
    addresses: string[],
    from: number,
    until: number,
    zone: string,
    excludeEventId: number | null,
  ): Promise<Availability[]>;
}
