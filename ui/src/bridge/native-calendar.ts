import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Availability,
  CalendarBridge,
  CalendarEvent,
  CalendarInfo,
  EventRespondResult,
  Invitation,
  Occurrence,
  Reminder,
  RespondResult,
} from "./calendar";

/** The calendar commands of the desktop shell; each is allow-listed. */
export const nativeCalendar: CalendarBridge = {
  available: true,
  listCalendars: (accountId) => invoke<CalendarInfo[]>("list_calendars", { accountId }),
  setCalendarColor: (calendarId, color) => invoke<void>("set_calendar_color", { calendarId, color }),
  reminders: {
    list: () => invoke<Reminder[]>("list_reminders"),
    dismiss: (items) => invoke<void>("dismiss_reminders", { items }),
    snooze: (items) => invoke<void>("snooze_reminders", { items }),
    openItem: (item) => invoke<void>("open_reminder_item", { item }),
    show: () => invoke<number>("show_reminders"),
    onChanged: (handler) => listen<number>("reminders-changed", () => handler()),
    onOpenItem: (handler) =>
      listen<{ eventId: number; recurrenceId: string | null; emailId?: number | null }>("reminder-open", (e) =>
        handler(e.payload.eventId, e.payload.recurrenceId, e.payload.emailId ?? undefined),
      ),
  },
  listOccurrences: (accountId, from, until, zone) =>
    invoke<Occurrence[]>("list_occurrences", { accountId, from, until, zone }),
  loadEvent: (eventId, recurrenceId) => invoke<CalendarEvent>("load_event", { eventId, recurrenceId }),
  createEvent: (accountId, calendarId, fields, notify) =>
    invoke<number>("create_event", { accountId, calendarId, fields, notify: notify ?? false }),
  updateEvent: (eventId, recurrenceId, scope, fields, calendarId, notify) =>
    invoke<void>("update_event", { eventId, recurrenceId, scope, fields, calendarId, notify: notify ?? false }),
  moveEvent: (eventId, recurrenceId, deltaSeconds, notify) =>
    invoke<void>("move_event", { eventId, recurrenceId, deltaSeconds, notify: notify ?? false }),
  deleteEvent: (eventId, recurrenceId, scope, notify) =>
    invoke<void>("delete_event", { eventId, recurrenceId, scope, notify: notify ?? false }),
  loadInvitation: (emailId, zone) => invoke<Invitation | null>("load_invitation", { emailId, zone }),
  respondInvitation: (emailId, response) => invoke<RespondResult>("respond_invitation", { emailId, response }),
  respondEvent: (eventId, response) => invoke<EventRespondResult>("respond_event", { eventId, response }),
  scheduling: true,
  proposeTime: (emailId, start, end) => invoke<void>("propose_time", { emailId, start, end }),
  lookupAvailability: (accountId, addresses, from, until, zone, excludeEventId) =>
    invoke<Availability[]>("lookup_availability", { accountId, addresses, from, until, zone, excludeEventId }),
};
