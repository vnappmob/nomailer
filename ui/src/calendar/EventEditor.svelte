<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  import { focusOrigin } from "../lib/focusOrigin";
  import type {
    AttendeeInput,
    CategoryDef,
    CalendarBridge,
    CalendarEvent,
    CalendarInfo,
    CoreBridge,
    Directory,
    EventInput,
    Scope,
    ShowAs,
  } from "../bridge";
  import { bookable, initialShowAs, showAsChoices, splitAttendees, type Room } from "./rooms";
  import ContextMenu from "../lib/ContextMenu.svelte";
  import { grouped } from "../lib/contextMenus";
  import OfficeNoApp from "../lib/OfficeNoApp.svelte";
  import { needsNoAppDialog, officeSupport, officeWays, openOffice } from "../lib/officeFiles";
  import AttachmentPreview from "../lib/AttachmentPreview.svelte";
  import Icon from "../lib/Icon.svelte";
  import { DEFAULT_MAX_ATTACHMENT, fileProblem, toBase64 } from "../lib/eventFiles";
  import { fileSize } from "../lib/format";
  import { previewKind } from "../lib/preview";
  import RecipientField from "../lib/RecipientField.svelte";
  import DateField from "../lib/DateField.svelte";
  import TimeField from "../lib/TimeField.svelte";
  import { formatRecipients, parseRecipients } from "../lib/recipients";
  import {
    REMINDERS,
    civilAdd,
    civilDiff,
    joinLocal,
    repeatChoice,
    repeatFor,
    splitLocal,
    type RepeatChoice,
    type WorkHours,
  } from "./dates";
  import { instantOf, localIn } from "./schedule";
  import SchedulingAssistant from "./SchedulingAssistant.svelte";
  import PopList, { type PopGroup } from "../lib/PopList.svelte";
  import { calendarNote, loadNewEventPrefs, saveLastUsedCalendar } from "./newEvent";

  /**
   * The event editor, laid out like Outlook's event window: title and
   * calendar, start and end with all day and time zone, repeat, location,
   * reminder, attendees with the scheduling assistant, description. Saving
   * and deleting go through the queue (invariant 2); a meeting the user
   * organizes is saved with Send, which asks the server to notify its
   * attendees. See "P3: calendar UI" and "P3: sending invitations and
   * free/busy" in the architecture document.
   */
  let {
    bridge,
    calendar,
    workHours,
    ownAddress,
    accountId,
    accountOfCalendar,
    calendars,
    styleOfCalendar,
    categories = [],
    hiddenCalendars = new Set<number>(),
    severalAccounts = false,
    onchoosecalendar,
    event,
    scope,
    initial,
    viewerZone,
    onsaved,
    ondelete,
    oncancel,
  }: {
    bridge: CoreBridge;
    calendar: CalendarBridge;
    workHours: WorkHours;
    /** The account's address: the organizer of a new meeting. */
    ownAddress: string;
    accountId: number;
    /**
     * The account of a calendar, when the list holds several accounts'
     * calendars (card ux-38, D50): the event is created in the chosen
     * calendar's account, and the list is grouped by account.
     */
    accountOfCalendar?: (calendarId: number | null) => { id: number; name: string; address: string } | null;
    calendars: CalendarInfo[];
    /** The custom properties of a calendar's colour. */
    styleOfCalendar: (id: number | null) => string;
    /** The master list of categories, offered as names (card p4-23). */
    categories?: CategoryDef[];
    /** Calendars unticked in the calendar column: an event saved in one is not on the grid (card ux-89). */
    hiddenCalendars?: ReadonlySet<number>;
    /** Two or more accounts have calendars: the calendar box names the account too (card ux-89). */
    severalAccounts?: boolean;
    /** "Choose where new events go…": opens Settings, Calendar (card ux-89). */
    onchoosecalendar?: () => void;
    /** The event to edit; null for a new one. */
    event: CalendarEvent | null;
    /** Which events of a series the change applies to. */
    scope: Scope;
    /** Start and end of a new event, on the viewer's clock. */
    /** `meeting`: opened by New meeting, so the attendees field takes the focus (card ux-117). */
    initial: { start: string; end: string; allDay: boolean; calendarId: number | null; title?: string; meeting?: boolean };
    viewerZone: string;
    onsaved: () => void;
    ondelete: (() => void) | null;
    oncancel: () => void;
  } = $props();

  const writable = $derived(calendars.filter((c) => c.mayWrite));
  const readOnly = $derived(event !== null && !event.mayWrite);
  const seriesScope = $derived(event === null || scope !== "occurrence");

  // The form edits a copy, taken once when the editor opens.
  const init = untrack(() => {
    const ev = event;
    const startText = ev?.start ?? initial.start;
    const endText = ev?.end ?? initial.end;
    const wasAllDay = ev?.allDay ?? initial.allDay;
    return {
      title: ev?.title ?? initial.title ?? "",
      location: ev?.location ?? "",
      description: ev?.description ?? "",
      calendarId:
        ev?.calendarIds[0] ??
        initial.calendarId ??
        calendars.find((c) => c.isDefault && c.mayWrite)?.id ??
        calendars.find((c) => c.mayWrite)?.id ??
        null,
      allDay: wasAllDay,
      startDate: splitLocal(startText).date,
      startTime: wasAllDay ? "09:00" : splitLocal(startText).time,
      // An all-day event ends at midnight after its last day; the editor shows the last day.
      endDate: splitLocal(wasAllDay ? civilAdd(endText, -86_400) : endText).date,
      endTime: wasAllDay ? "09:30" : splitLocal(endText).time,
      timeZone: ev ? (ev.timeZone ?? (ev.allDay ? viewerZone : "")) : viewerZone,
      repeat: repeatChoice(ev?.repeat ?? null, ev?.repeatCustom ?? false),
      repeatEnd: (ev?.repeat?.until ? "until" : ev?.repeat?.count ? "count" : "never") as "never" | "until" | "count",
      repeatUntil: ev?.repeat?.until ?? "",
      repeatCount: ev?.repeat?.count ?? 10,
      reminder: ev ? ev.reminderMinutes : 15,
      original: ev?.repeat ?? null,
      isNew: ev === null,
      categories: (ev?.categories ?? []).join(", "),
      attendees: formatRecipients(
        splitAttendees(ev?.attendees ?? []).people.map((a) => ({ name: a.name, email: a.email, valid: true })),
      ),
      rooms: splitAttendees(ev?.attendees ?? []).rooms,
      // An invitation offers only Free and Busy (card p4-21, D44).
      organizer: ev === null || ev.isOrganizer !== false,
      showAs: initialShowAs(ev?.showAs, ev === null || ev.isOrganizer !== false),
      private: ev?.private ?? false,
    };
  });
  /** Rooms and resources booked on the event (card p4-21). */
  let rooms = $state<Room[]>(init.rooms);
  /** Attachments (card p4-22): the event's, less those removed, and files picked here. */
  const initialFiles = untrack(() => event?.attachments ?? []);
  let keptFiles = $state(initialFiles.map((a) => a.key));
  let newFiles = $state<{ id: number; name: string; contentType: string; size: number; file: File }[]>([]);
  let fileInput: HTMLInputElement | undefined = $state();
  let previewKey = $state<string | null>(null);
  let nextFile = 0;
  const canAttach = $derived(event === null ? calendar.available : event.canAttach !== false);
  const maxAttachment = $derived(event?.maxAttachment ?? DEFAULT_MAX_ATTACHMENT);
  const filesChanged = $derived(newFiles.length > 0 || keptFiles.length !== initialFiles.length);

  function pickFiles(list: FileList | null) {
    error = null;
    for (const file of Array.from(list ?? [])) {
      const problem = fileProblem(file.name, file.size, maxAttachment);
      if (problem) {
        error = problem;
        continue;
      }
      newFiles.push({ id: nextFile++, name: file.name, contentType: file.type, size: file.size, file });
    }
  }

  async function filesInput(): Promise<EventInput["attachments"]> {
    if (!filesChanged) return null;
    const add = [];
    for (const f of newFiles) {
      add.push({ name: f.name, contentType: f.contentType, dataBase64: toBase64(new Uint8Array(await f.file.arrayBuffer())) });
    }
    return { keep: [...keptFiles], add };
  }

  async function openFile(key: string, name: string, open: boolean) {
    if (!event) return;
    try {
      await bridge.saveEventAttachment(event.eventId, key, name, open);
    } catch (e) {
      const why = e instanceof Error ? e.message : String(e);
      if (open && needsNoAppDialog(name, why)) noApp = { key, name };
      else error = why;
    }
  }

  /** The menu of an attached Office file, and the one no app can open (card ux-142). */
  let officeMenu = $state<{ key: string; name: string; x: number; y: number } | null>(null);
  let noApp = $state<{ key: string; name: string } | null>(null);
  const isOffice = (name: string) => bridge.showsOfficeFiles && officeSupport(name) !== null;

  async function showOffice(key: string, name: string) {
    if (event) error = await openOffice(bridge, { kind: "event", eventId: event.eventId, key }, name);
  }
  const openOfficeFile = (key: string, name: string) =>
    officeWays(bridge, name)?.here ? showOffice(key, name) : openFile(key, name, true);

  function officeItems({ key, name }: { key: string; name: string }) {
    const ways = officeWays(bridge, name);
    const then = (run: () => unknown) => () => {
      officeMenu = null;
      void run();
    };
    return grouped(
      [
        { label: "Open", onselect: then(() => openOfficeFile(key, name)) },
        ways !== null && { label: ways.other, onselect: then(() => (ways.here ? openFile(key, name, true) : showOffice(key, name))) },
      ],
      [{ label: "Save…", onselect: then(() => openFile(key, name, false)) }],
    );
  }
  let showAs = $state<ShowAs>(init.showAs);
  let isPrivate = $state(init.private);
  /** The cached directory, for Add room; read from the store. */
  let directory = $state<Directory | null>(null);
  let roomPicker = $state(false);
  let roomQuery = $state("");
  const roomChoices = $derived(directory ? bookable(directory.entries, roomQuery, rooms) : []);
  function addRoom(e: { email: string | null; name: string; kind: string }) {
    if (e.email === null) return;
    rooms = [...rooms, { email: e.email, name: e.name, kind: e.kind }];
    roomPicker = false;
    roomQuery = "";
  }
  function removeRoom(email: string) {
    rooms = rooms.filter((r) => r.email.toLowerCase() !== email.toLowerCase());
  }
  let attendeesText = $state(init.attendees);
  let title = $state(init.title);
  let location = $state(init.location);
  /** Category names, separated by commas (card p4-23). */
  let categoriesText = $state(init.categories);
  let description = $state(init.description);
  let calendarId = $state<number | null>(init.calendarId);
  /** The account the event is saved in: the chosen calendar's (D50), else the one given. */
  const owner = $derived(accountOfCalendar?.(calendarId) ?? { id: accountId, name: "", address: ownAddress });
  /** The calendars by account, for the Calendar list when it holds several accounts. */
  const byAccount = $derived.by(() => {
    const out: { id: number; name: string; calendars: CalendarInfo[] }[] = [];
    for (const c of calendars) {
      const a = accountOfCalendar?.(c.id) ?? { id: accountId, name: "" };
      const g = out.find((x) => x.id === a.id);
      if (g) g.calendars.push(c);
      else out.push({ id: a.id, name: a.name, calendars: [c] });
    }
    return out;
  });
  const calendarName = $derived(calendars.find((c) => c.id === calendarId)?.name ?? "");
  const calendarAccount = $derived(severalAccounts ? (accountOfCalendar?.(calendarId)?.name ?? null) : null);
  /** The choices of Settings, read when the editor opens: they explain the rows of the list. */
  const newEventPrefs = untrack(() => loadNewEventPrefs(() => localStorage));
  let calendarOpen = $state(false);
  let calendarBox = $state<HTMLButtonElement | null>(null);
  const calendarGroups = $derived.by<PopGroup[]>(() =>
    byAccount.map((g) => ({
      heading: byAccount.length > 1 ? g.name : undefined,
      items: g.calendars.map((c) => ({
        value: String(c.id),
        label: c.name,
        swatch: styleOfCalendar(c.id),
        note: event === null ? calendarNote(c, newEventPrefs) : c.mayWrite ? null : "Read-only",
        disabled: !c.mayWrite,
      })),
    })),
  );
  /** A new event in a calendar the column hides would seem to vanish: say so before saving. */
  const hiddenNote = $derived(event === null && calendarId !== null && hiddenCalendars.has(calendarId) ? `${calendarName} is hidden in the calendar view.` : null);
  let allDay = $state(init.allDay);
  let startDate = $state(init.startDate);
  let startTime = $state(init.startTime);
  let endDate = $state(init.endDate);
  let endTime = $state(init.endTime);
  let timeZone = $state<string>(init.timeZone);
  const initialRepeat = init.repeat;
  let repeat = $state<RepeatChoice>(init.repeat);
  let repeatEnd = $state(init.repeatEnd);
  let repeatUntil = $state(init.repeatUntil);
  let repeatCount = $state(init.repeatCount);
  const initialReminder = init.reminder;
  let reminder = $state<number | null>(init.reminder);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let titleBox = $state<HTMLInputElement | null>(null);

  // Closing the editor gives the focus back to New event or the event it came from.
  onDestroy(focusOrigin());
  onMount(() => {
    const people = initial.meeting ? document.getElementById("event-attendees") : null;
    (people ?? titleBox)?.focus();
  });
  // The directory of the event's account, read from the store only; a failure hides Add room.
  $effect(() => {
    const id = owner.id;
    bridge.directoryList(id).then(
      (d) => {
        if (owner.id === id) directory = d;
      },
      () => {
        if (owner.id === id) directory = null;
      },
    );
  });

  const zones = $derived.by(() => {
    const list = (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf?.("timeZone") ?? [];
    const all = new Set([...list, viewerZone, ...(timeZone ? [timeZone] : [])]);
    return [...all].sort();
  });

  // Moving the start keeps the length, as Outlook does.
  let lastStart = joinLocal(init.startDate, init.allDay ? "00:00" : init.startTime);
  function startChanged() {
    const now = joinLocal(startDate, allDay ? "00:00" : startTime);
    const before = lastStart;
    lastStart = now;
    if (!before) return;
    const moved = civilDiff(before, now);
    const end = civilAdd(joinLocal(endDate, allDay ? "00:00" : endTime), moved);
    endDate = splitLocal(end).date;
    if (!allDay) endTime = splitLocal(end).time;
  }

  const repeatText = $derived.by(() => {
    const base: Record<RepeatChoice, string> = {
      none: "",
      daily: "Every day",
      weekdays: "Every weekday",
      weekly: `Every week on ${new Date(`${startDate}T12:00:00`).toLocaleDateString(undefined, { weekday: "long" })}`,
      monthly: `Every month on day ${Number(startDate.slice(8, 10))}`,
      yearly: "Every year",
      custom: "A pattern set in another app; it is kept unless you choose another",
    };
    if (repeat === "none" || repeat === "custom") return base[repeat];
    const end =
      repeatEnd === "until" && repeatUntil
        ? ` until ${new Date(`${repeatUntil}T12:00:00`).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" })}`
        : repeatEnd === "count"
          ? `, ${repeatCount} times`
          : "";
    return base[repeat] + end;
  });

  const STATUS: Record<string, string> = {
    accepted: "✓ Accepted",
    tentative: "? Tentative",
    declined: "✗ Declined",
    "needs-action": "No reply",
  };
  const attendees = $derived((event?.participants ?? []).filter((p) => !p.roles.includes("owner") || p.roles.length > 1));

  // Attendees are edited by the organizer, on the series (invariant 5: the
  // shell says whether it can schedule at all).
  const canSchedule = $derived(calendars.find((c) => c.id === calendarId)?.canSchedule ?? false);
  const editsAttendees = $derived(
    calendar.scheduling && !readOnly && seriesScope && (event === null || event.isOrganizer === true),
  );
  const mayNotify = $derived(editsAttendees && (event === null ? canSchedule : event.canNotify === true));
  // Card p5-15 (`cal-event-edit-dav`): invitations sent as mail from the
  // paired mail account, or not at all for want of one.
  const route = $derived(event === null ? calendars.find((c) => c.id === calendarId) : event);
  const sendsFrom = $derived(route?.sendsFrom ?? null);
  const noMailFor = $derived(route?.noMailFor ?? null);
  const peopleList = $derived(parseRecipients(attendeesText));
  /** People and rooms: rooms are participants too, told by Send like attendees. */
  const attendeeList = $derived([
    ...peopleList,
    ...rooms.map((r) => ({ name: r.name, email: r.email, valid: true })),
  ]);
  const roomKind = $derived(new Map(rooms.map((r) => [r.email.toLowerCase(), r.kind])));
  const initialEmails = new Set(
    [...parseRecipients(init.attendees).map((r) => r.email), ...init.rooms.map((r) => r.email)].map((e) => e.toLowerCase()),
  );
  const attendeesChanged = $derived(
    attendeeList.length !== initialEmails.size || attendeeList.some((r) => !initialEmails.has(r.email.toLowerCase())),
  );
  const added = $derived(attendeeList.filter((r) => !initialEmails.has(r.email.toLowerCase())).length);
  const removed = $derived(
    [...initialEmails].filter((e) => !attendeeList.some((r) => r.email.toLowerCase() === e)).length,
  );
  const sends = $derived(mayNotify && (attendeeList.length > 0 || removed > 0));
  const answerOf = $derived(new Map((event?.attendees ?? []).map((a) => [a.email.toLowerCase(), a.status])));
  const roleOf = $derived(new Map((event?.attendees ?? []).map((a) => [a.email.toLowerCase(), a.role])));
  function note(email: string): string | null {
    const status = answerOf.get(email.toLowerCase());
    return status ? (STATUS[status] ?? status) : null;
  }

  const sendNote = $derived.by(() => {
    const n = attendeeList.length;
    const who = n === 1 ? "1 attendee gets" : `${n} attendees get`;
    if (n === 0) return `${removed === 1 ? "1 attendee gets" : `${removed} attendees get`} a cancellation.`;
    if (event === null) return `${who} an invitation.`;
    if (added > 0 && added === n) return `${who} an invitation.`;
    return `${who} an update${added > 0 ? `; ${added} new` : ""}.`;
  });

  // The event's slot as instants, for the assistant.
  const slotZone = $derived(timeZone || null);
  const slotStart = $derived(instantOf(joinLocal(startDate, startTime), slotZone));
  const slotEnd = $derived(instantOf(joinLocal(endDate, endTime), slotZone));
  const people = $derived([
    { email: event?.organizer ?? owner.address, name: null, role: "organizer" },
    ...attendeeList
      .filter((r) => r.valid)
      .map((r) => ({
        email: r.email,
        name: r.name,
        role: roomKind.has(r.email.toLowerCase()) ? "room" : (roleOf.get(r.email.toLowerCase()) ?? "required"),
      })),
  ]);

  /** Moves the event to a slot picked in the assistant, keeping its length. */
  function pickSlot(t: number) {
    const length = slotEnd - slotStart;
    const start = splitLocal(localIn(t, slotZone));
    const end = splitLocal(localIn(t + length, slotZone));
    startDate = start.date;
    startTime = start.time.slice(0, 5);
    endDate = end.date;
    endTime = end.time.slice(0, 5);
    lastStart = joinLocal(startDate, startTime);
  }

  /** The names typed, trimmed, without empties and repeats (without regard to case); the master list gives the case. */
  function categoryNames(text: string): string[] {
    const out: string[] = [];
    for (const raw of text.split(",")) {
      const typed = raw.trim();
      if (typed === "" || out.some((o) => o.toLowerCase() === typed.toLowerCase())) continue;
      out.push(categories.find((c) => c.name.toLowerCase() === typed.toLowerCase())?.name ?? typed);
    }
    return out;
  }

  function input(): EventInput {
    const start = joinLocal(startDate, allDay ? "00:00" : startTime);
    const end = allDay ? civilAdd(joinLocal(endDate, "00:00"), 86_400) : joinLocal(endDate, endTime);
    const until = repeatEnd === "until" ? repeatUntil || null : null;
    const count = repeatEnd === "count" ? Math.max(1, Math.round(repeatCount)) : null;
    const pattern = repeatFor(repeat, new Date(`${startDate}T12:00:00`), until, count);
    const original = init.original;
    const repeatChanged =
      pattern !== undefined &&
      (repeat !== initialRepeat ||
        (pattern?.until ?? null) !== (original?.until ?? null) ||
        (pattern?.count ?? null) !== (original?.count ?? null));
    return {
      title: title.trim(),
      description: description.trim() ? description : null,
      location: location.trim() ? location.trim() : null,
      start,
      end,
      timeZone: allDay ? null : timeZone || null,
      allDay,
      repeatChanged: seriesScope && (init.isNew ? pattern !== null && pattern !== undefined : repeatChanged),
      repeat: pattern ?? null,
      reminderChanged: reminder !== initialReminder || init.isNew,
      reminderMinutes: reminder,
      categories: categoriesText === init.categories ? null : categoryNames(categoriesText),
      attendees:
        editsAttendees && attendeesChanged
          ? attendeeList.map(
              (r): AttendeeInput => ({ email: r.email, name: r.name, kind: roomKind.get(r.email.toLowerCase()) ?? null }),
            )
          : null,
      showAs: showAs === init.showAs ? null : showAs,
      private: isPrivate === init.private ? null : isPrivate,
    };
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (readOnly) return oncancel();
    const fields = input();
    if (!fields.allDay && civilDiff(fields.start, fields.end) < 0) {
      error = "The end is before the start. Change the end time and try again.";
      return;
    }
    if (fields.allDay && civilDiff(fields.start, fields.end) <= 0) {
      error = "The last day is before the first day. Change the end date and try again.";
      return;
    }
    if (calendarId === null) {
      error = "Choose a calendar for the event.";
      return;
    }
    const bad = editsAttendees ? attendeeList.find((r) => !r.valid) : undefined;
    if (bad) {
      error = `“${bad.email}” is not an email address. Correct or remove it, then try again.`;
      return;
    }
    busy = true;
    error = null;
    try {
      fields.attachments = await filesInput();
      if (event === null) {
        await calendar.createEvent(owner.id, calendarId, fields, sends);
      } else {
        const moved = seriesScope && calendarId !== event.calendarIds[0] ? calendarId : null;
        await calendar.updateEvent(event.eventId, event.recurrenceId, scope, fields, moved, sends);
      }
      if (event === null) saveLastUsedCalendar(() => localStorage, calendarId);
      onsaved();
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }

  const heading = $derived(
    event === null
      ? "New event"
      : scope === "occurrence"
        ? "Edit this event"
        : scope === "following"
          ? "Edit this and following events"
          : event.recurring
            ? "Edit series"
            : "Edit event",
  );
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={(e) => e.key === "Escape" && oncancel()}>
  <div class="dialog dlg-xl editor" role="dialog" aria-modal="true" aria-label={heading}>
  <form class="form" onsubmit={save}>
    <fieldset disabled={busy || readOnly}>
      <legend class="visually-hidden">{heading}</legend>
      <div class="top">
        <input class="title" bind:this={titleBox} bind:value={title} placeholder="Add a title" aria-label="Title" />
        <button
          type="button"
          class="cal"
          style={styleOfCalendar(calendarId)}
          bind:this={calendarBox}
          aria-label="Calendar: {calendarName}{calendarAccount ? `, ${calendarAccount}` : ''}"
          aria-haspopup="listbox"
          aria-expanded={calendarOpen}
          disabled={!seriesScope}
          onclick={() => (calendarOpen = !calendarOpen)}
        >
          <span class="swatch" aria-hidden="true"></span>
          <span class="cal-name">{calendarName}</span>{#if calendarAccount}<span class="cal-account">· {calendarAccount}</span>{/if}
          <Icon name="chevronDown" size={12} />
        </button>
      </div>
      <!-- Only a heading that says something the empty or filled title does not:
           which occurrences of a series change (F32). -->
      {#if heading !== "New event" && heading !== "Edit event"}<p class="kicker">{heading}</p>{/if}

      <div class="grid">
        <span class="label">Start</span>
        <div class="line">
          <DateField bind:value={startDate} onchange={startChanged} label="Start date" required />
          {#if !allDay}<TimeField bind:value={startTime} onchange={startChanged} label="Start time" required />{/if}
          <span class="to">to</span>
          <DateField bind:value={endDate} label="End date" required />
          {#if !allDay}<TimeField bind:value={endTime} label="End time" required />{/if}
          <label class="check"><input type="checkbox" bind:checked={allDay} /> All day</label>
          {#if !allDay}
            <select class="zone" bind:value={timeZone} aria-label="Time zone">
              <option value="">Floating (no time zone)</option>
              {#each zones as z (z)}<option value={z}>{z.replaceAll("_", " ")}</option>{/each}
            </select>
          {/if}
        </div>

        <span class="label">Repeat</span>
        <div class="line">
          <select bind:value={repeat} aria-label="Repeat" disabled={!seriesScope}>
            <option value="none">Does not repeat</option>
            <option value="daily">Every day</option>
            <option value="weekdays">Every weekday</option>
            <option value="weekly">Every week</option>
            <option value="monthly">Every month</option>
            <option value="yearly">Every year</option>
            {#if initialRepeat === "custom"}<option value="custom">Custom (kept)</option>{/if}
          </select>
          {#if repeat !== "none" && repeat !== "custom" && seriesScope}
            <select bind:value={repeatEnd} aria-label="Repeat ends">
              <option value="never">No end date</option>
              <option value="until">Until</option>
              <option value="count">Number of times</option>
            </select>
            {#if repeatEnd === "until"}<DateField bind:value={repeatUntil} label="Last day" min={startDate} required />{/if}
            {#if repeatEnd === "count"}<input class="count" type="number" min="1" max="999" bind:value={repeatCount} aria-label="Number of times" />{/if}
          {/if}
          <span class="hint">{seriesScope ? repeatText : "The pattern belongs to the series."}</span>
        </div>

        <span class="label">Location</span>
        <div class="line">
          <input class="grow" bind:value={location} placeholder="Add a location" aria-label="Location" />
          <span class="label inline">Reminder</span>
          <select bind:value={reminder} aria-label="Reminder">
            {#each REMINDERS as r (r.minutes)}<option value={r.minutes}>{r.label}</option>{/each}
            {#if initialReminder !== null && !REMINDERS.some((r) => r.minutes === initialReminder)}
              <option value={initialReminder}>{initialReminder} minutes before</option>
            {/if}
          </select>
        </div>

        <label class="label" for="event-show-as">Show as</label>
        <div class="line">
          <select id="event-show-as" bind:value={showAs} aria-label="Show as">
            {#each showAsChoices(init.organizer) as c (c.value)}<option value={c.value}>{c.label}</option>{/each}
          </select>
          <label class="check" title={init.organizer ? "" : "Set by the organizer"}>
            <input type="checkbox" bind:checked={isPrivate} disabled={!init.organizer} />
            Private
          </label>
          <span class="hint">{isPrivate ? "Others who see this calendar see only the time." : ""}</span>
        </div>

        <label class="label" for="event-categories">Categories</label>
        <div class="line">
          <input
            id="event-categories"
            class="grow"
            list="event-category-names"
            bind:value={categoriesText}
            placeholder="None"
            aria-label="Categories"
            autocomplete="off"
          />
          <datalist id="event-category-names">
            {#each categories as c (c.name)}<option value={c.name}></option>{/each}
          </datalist>
        </div>

        {#if canAttach || initialFiles.length > 0}
          <span class="label" id="event-files-label">Attachments</span>
          <div class="line chips files" role="group" aria-labelledby="event-files-label">
            {#each initialFiles.filter((a) => keptFiles.includes(a.key)) as a (a.key)}
              <span class="chip file" title={a.name}>
                {#if event && isOffice(a.name)}
                  <button type="button" class="quiet office-name" title={`Open ${a.name}`} onclick={() => void openOfficeFile(a.key, a.name)}>
                    <span class="file-name">{a.name}</span>
                  </button>
                {:else}
                  <span class="file-name">{a.name}</span>
                {/if}
                <small>{a.pending ? "Waiting to upload" : a.size !== null ? fileSize(a.size) : ""}</small>
                {#if event && previewKind(a.name, a.contentType) !== null}
                  <button type="button" class="quiet x" aria-label={`Preview ${a.name}`} title="Preview" onclick={() => (previewKey = a.key)}>
                    <Icon name="search" size={12} />
                  </button>
                {/if}
                {#if event && isOffice(a.name)}
                  <button
                    type="button"
                    class="quiet x"
                    aria-label={`More actions for ${a.name}`}
                    aria-haspopup="menu"
                    onclick={(e) => {
                      const box = e.currentTarget.getBoundingClientRect();
                      officeMenu = { key: a.key, name: a.name, x: box.left, y: box.bottom };
                    }}
                  >
                    <Icon name="chevronDown" size={12} />
                  </button>
                {:else if event}
                  <button type="button" class="quiet x" aria-label={`Open ${a.name}`} title="Open" onclick={() => void openFile(a.key, a.name, true)}>
                    <Icon name="external" size={12} />
                  </button>
                  <button type="button" class="quiet x" aria-label={`Save ${a.name}`} title="Save…" onclick={() => void openFile(a.key, a.name, false)}>
                    <Icon name="import" size={12} />
                  </button>
                {/if}
                {#if !readOnly && canAttach}
                  <button type="button" class="quiet x" aria-label={`Remove ${a.name}`} onclick={() => (keptFiles = keptFiles.filter((k) => k !== a.key))}>×</button>
                {/if}
              </span>
            {/each}
            {#each newFiles as f (f.id)}
              <span class="chip file new" title={f.name}>
                <span class="file-name">{f.name}</span>
                <small>{fileSize(f.size)}</small>
                <button type="button" class="quiet x" aria-label={`Remove ${f.name}`} onclick={() => (newFiles = newFiles.filter((n) => n.id !== f.id))}>×</button>
              </span>
            {/each}
            {#if !readOnly && canAttach}
              <button type="button" class="quiet" onclick={() => fileInput?.click()}><Icon name="attach" size={14} /> Attach file</button>
              <input
                bind:this={fileInput}
                class="visually-hidden"
                type="file"
                multiple
                tabindex="-1"
                aria-hidden="true"
                onchange={(e) => {
                  pickFiles(e.currentTarget.files);
                  e.currentTarget.value = "";
                }}
              />
            {/if}
          </div>
        {/if}

        {#if editsAttendees && (rooms.length > 0 || directory?.state === "listed")}
          <span class="label">Rooms</span>
          <div class="line chips rooms">
            {#each rooms as r (r.email)}
              <span class="chip room" title={r.email}>
                <span class="pin" aria-hidden="true">{r.kind === "resource" ? "▣" : "⌖"}</span>
                {r.name ?? r.email}
                <small>{note(r.email) ?? (event === null ? "" : STATUS["needs-action"])}</small>
                <button type="button" class="quiet x" aria-label={`Remove ${r.name ?? r.email}`} onclick={() => removeRoom(r.email)}>×</button>
              </span>
            {/each}
            {#if directory?.state === "listed"}
              <span class="room-add">
                <button type="button" class="quiet" aria-expanded={roomPicker} onclick={() => (roomPicker = !roomPicker)}>
                  <span aria-hidden="true">⌖</span> Add room
                </button>
                {#if roomPicker}
                  <div class="room-popover" role="dialog" aria-label="Add room">
                    <!-- svelte-ignore a11y_autofocus -->
                    <input
                      type="search"
                      bind:value={roomQuery}
                      placeholder="Room or resource"
                      aria-label="Room or resource"
                      autofocus
                      onkeydown={(e) => {
                        if (e.key === "Escape") {
                          e.stopPropagation();
                          roomPicker = false;
                        }
                      }}
                    />
                    {#if roomChoices.length === 0}
                      <p class="hint">
                        {directory.entries.some((d) => d.kind === "location" || d.kind === "resource")
                          ? "No room matches."
                          : "Your server lists no rooms or resources."}
                      </p>
                    {:else}
                      <ul role="listbox" aria-label="Rooms and resources">
                        {#each roomChoices as c (c.id)}
                          <li role="option" aria-selected="false">
                            <button type="button" class="quiet room-row" onclick={() => addRoom(c)}>
                              <span aria-hidden="true">{c.kind === "resource" ? "▣" : "⌖"}</span>
                              <span class="room-name">{c.name}</span>
                              <small>{c.description ?? (c.kind === "resource" ? "Resource" : "Room")}</small>
                            </button>
                          </li>
                        {/each}
                      </ul>
                    {/if}
                  </div>
                {/if}
              </span>
            {/if}
          </div>
        {/if}

        {#if editsAttendees}
          <label class="label" for="event-attendees">Attendees</label>
          <div class="attendees">
            <RecipientField {bridge} accountId={owner.id} id="event-attendees" label="Attendees" bind:value={attendeesText} onchange={() => {}} {note} placeholder="Add people" />
          </div>
        {:else if attendees.length > 0}
          <span class="label">Attendees</span>
          <div class="line chips">
            {#each attendees as p, i (i)}
              <span class="chip" title={p.email ?? ""}>{p.name ?? p.email ?? "Unknown"} <small>{STATUS[p.status] ?? p.status}</small></span>
            {/each}
          </div>
        {/if}
      </div>

      {#if editsAttendees && people.length > 1 && !allDay}
        <SchedulingAssistant
          {calendar}
          accountId={owner.id}
          eventId={event?.eventId ?? null}
          {people}
          start={slotStart}
          end={slotEnd}
          {viewerZone}
          {workHours}
          onpick={pickSlot}
        />
      {/if}

      <textarea bind:value={description} rows="5" placeholder="Add a description" aria-label="Description"></textarea>
    </fieldset>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="footer">
      {#if ondelete && event && event.mayDelete}
        <button type="button" class="link danger" onclick={ondelete}>
          {event.canNotify && (event.attendees?.length ?? 0) > 0 ? "Cancel meeting…" : "Delete…"}
        </button>
      {/if}
      <span class="note">
        {#if hiddenNote}
          {hiddenNote}
        {:else if readOnly}
          This calendar is read-only.
        {:else if sends && sendsFrom}
          Invitations are sent from {sendsFrom.email} ({sendsFrom.account}). {sendNote.replace(/\.$/, "")}; sent when you're online.
        {:else if sends}
          {sendNote} Works offline: sent when you reconnect.
        {:else if editsAttendees && attendeeList.length > 0 && noMailFor}
          Invitations can't be sent from this calendar: no mail account for {noMailFor}.
        {:else if editsAttendees && attendeeList.length > 0}
          This server does not send invitations; attendees are not notified.
        {:else if attendees.length > 0 && event?.isOrganizer === false}
          You are an attendee: changes stay in your calendar.
        {:else if attendees.length > 0 && !editsAttendees}
          Attendees are not notified of changes here.
        {:else}
          Works offline: saved now, sent when you reconnect.
        {/if}
      </span>
      <button type="button" onclick={oncancel}>{readOnly ? "Close" : "Cancel"}</button>
      {#if !readOnly}
        <button class="primary" type="submit" disabled={busy}>
          {busy ? (sends ? "Sending…" : "Saving…") : sends ? "Send" : "Save"}
        </button>
      {/if}
    </div>
  </form>
  </div>
</div>

{#if calendarOpen && calendarBox}
  <PopList
    anchor={calendarBox}
    groups={calendarGroups}
    selected={calendarId === null ? null : String(calendarId)}
    label="Calendar"
    footer={event === null && onchoosecalendar ? { label: "Choose where new events go…", onselect: () => { calendarOpen = false; onchoosecalendar(); } } : null}
    onselect={(v) => {
      calendarId = Number(v);
      calendarOpen = false;
    }}
    onclose={() => (calendarOpen = false)}
  />
{/if}

{#if officeMenu}
  <ContextMenu x={officeMenu.x} y={officeMenu.y} label="Attachment" items={officeItems(officeMenu)} onclose={() => (officeMenu = null)} />
{/if}
{#if noApp}
  {@const file = noApp}
  <OfficeNoApp
    name={file.name}
    onopenhere={officeSupport(file.name) === "shown" ? () => { void showOffice(file.key, file.name); noApp = null; } : undefined}
    onsave={() => { void openFile(file.key, file.name, false); noApp = null; }}
    onclose={() => (noApp = null)}
  />
{/if}

{#if previewKey && event}
  {@const ev = event}
  {@const file = initialFiles.find((a) => a.key === previewKey)}
  {#if file}
    <AttachmentPreview
      name={file.name}
      contentType={file.contentType}
      size={file.size}
      load={() => bridge.eventAttachmentData(ev.eventId, file.key)}
      onopen={() => void openFile(file.key, file.name, true)}
      onsave={() => void openFile(file.key, file.name, false)}
      onclose={() => (previewKey = null)}
    />
  {/if}
{/if}

<style>
  .office-name {
    min-width: 0;
    min-height: 0;
    padding: 0;
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    min-width: 0;
  }
  .top {
    display: flex;
    gap: var(--space-4);
    align-items: center;
  }
  input.title {
    flex: 1;
    font-size: var(--text-xl);
    font-weight: var(--weight-strong);
    border: 0;
    border-bottom: 1px solid var(--line-strong);
    border-radius: 0;
    background: transparent;
    padding: var(--space-2) 0;
    height: auto;
  }
  /* Focus shows as an accent underline, like the composer's header fields,
     not a box around a title that is drawn as a line (ux-01). */
  input.title:focus-visible {
    outline: 0;
    border-bottom-color: var(--accent);
    box-shadow: inset 0 -1px 0 var(--accent);
  }
  .cal {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  button.cal {
    max-width: 22rem;
    min-height: 28px;
    padding: 0 var(--space-3);
    font-weight: 400;
  }
  .cal-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cal-account {
    color: var(--text-tertiary);
    white-space: nowrap;
  }
  .swatch {
    flex-shrink: 0;
    width: 12px;
    height: 12px;
    border-radius: 3px;
    background: var(--c);
  }
  .kicker {
    margin: calc(-1 * var(--space-2)) 0 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .grid {
    display: grid;
    grid-template-columns: 6rem 1fr;
    gap: var(--space-4);
    align-items: center;
  }
  .label {
    font-size: var(--text-md);
    color: var(--text-secondary);
  }
  .label.inline {
    margin-left: var(--space-4);
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    align-items: center;
    min-width: 0;
  }
  .grow {
    flex: 1;
    min-width: 12rem;
  }
  .to {
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  .zone {
    max-width: 16rem;
  }
  .count {
    width: 5rem;
  }
  .hint {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .chips {
    gap: var(--space-2);
  }
  /* The recipient field is borderless in the composer, where header fields
     read as lines of a letter; in the event form it is a field like the
     others (ux-01). */
  .check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  .rooms .room {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .rooms .x,
  .files .x {
    padding: 0 4px;
    line-height: 1;
  }
  .files {
    flex-wrap: wrap;
  }
  .file {
    align-items: center;
    max-width: 100%;
  }
  .file-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 16rem;
  }
  .room-add {
    position: relative;
  }
  .room-popover {
    position: absolute;
    z-index: 20;
    top: calc(100% + 4px);
    left: 0;
    min-width: 260px;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface-raised);
    box-shadow: var(--shadow-popover, 0 6px 24px rgb(0 0 0 / 0.18));
  }
  .room-popover input {
    width: 100%;
  }
  .room-popover ul {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    max-height: 220px;
    overflow: auto;
  }
  .room-row {
    display: grid;
    grid-template-columns: 16px 1fr;
    gap: 0 8px;
    width: 100%;
    text-align: left;
  }
  .room-row small {
    grid-column: 2;
    color: var(--text-tertiary);
  }
  .attendees {
    min-width: 0;
    padding: 0 var(--space-3);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    background: var(--surface);
  }
  .attendees:focus-within {
    border-color: var(--accent);
    outline: 2px solid var(--focus);
  }
  .attendees :global(.field:focus-within) {
    box-shadow: none;
  }
  .chip {
    display: inline-flex;
    gap: var(--space-2);
    align-items: baseline;
    padding: var(--space-1) var(--space-4);
    border-radius: var(--radius-full);
    background: var(--surface-sunken);
    font-size: var(--text-sm);
  }
  .chip small {
    color: var(--text-tertiary);
  }
  textarea {
    resize: vertical;
    min-height: 6rem;
  }
  .error {
    margin: 0;
    font-size: var(--text-md);
  }
  .footer {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-4));
  }
  .note {
    flex: 1;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
