<script lang="ts">
  import { onMount } from "svelte";
  import type { CalendarBridge, CalendarEvent, EventResponse, Occurrence } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import RefusedAnswer from "../lib/RefusedAnswer.svelte";
  import { answerFor } from "../lib/refusedPim";
  import { refusedPim } from "../lib/refusedStore.svelte";

  /**
   * Details of an event next to where it was clicked (design system,
   * "Calendar event"): time, location, calendar, organizer and attendees with
   * their answers, and Edit and Delete.
   */
  let {
    calendar,
    occurrence,
    anchor,
    calendarName,
    colourStyle,
    onedit,
    ondelete,
    onclose,
    ondismissrefused,
  }: {
    calendar: CalendarBridge;
    occurrence: Occurrence;
    anchor: DOMRect;
    calendarName: string;
    /** The custom properties of the event's calendar. */
    colourStyle: string;
    onedit: () => void;
    /** Absent in a read-only place (My Day in Mail, card ux-118): no Delete, and the main button opens the event in Calendar. */
    ondelete?: () => void;
    onclose: () => void;
    /** Dismisses the refused answer shown above the answer buttons (card ux-87). */
    ondismissrefused?: (id: number, accountId: number) => void;
  } = $props();

  // The last answer to this meeting was refused (card ux-87, decision 3): the
  // invitation card's line, above the answer buttons.
  const refused = $derived(answerFor(refusedPim.items, { eventId: occurrence.eventId }));
  /** The refused answer a new answer is being saved over: "Saving your answer…" until the list changes. */
  let savingOver = $state<number | null>(null);

  let event = $state<CalendarEvent | null>(null);
  let error = $state<string | null>(null);
  let box = $state<HTMLDivElement | null>(null);

  onMount(() => {
    calendar.loadEvent(occurrence.eventId, occurrence.recurrenceId).then(
      (e) => (event = e),
      (e) => (error = String(e)),
    );
    box?.focus();
  });

  const WIDTH = 320;
  const left = $derived(
    anchor.right + WIDTH + 12 < window.innerWidth ? anchor.right + 8 : Math.max(8, anchor.left - WIDTH - 8),
  );
  const top = $derived(Math.min(Math.max(8, anchor.top), window.innerHeight - 300));

  function when(o: Occurrence): string {
    const s = new Date(o.start);
    const e = new Date(o.end);
    const day = s.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
    if (o.allDay) {
      const last = new Date(o.end - 1);
      return last.toDateString() === s.toDateString()
        ? `${day} · all day`
        : `${day} – ${last.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}`;
    }
    const t = (d: Date) => d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
    return `${day} · ${t(s)}–${t(e)}`;
  }

  const STATUS: Record<string, string> = {
    accepted: "Accepted",
    tentative: "Tentative",
    declined: "Declined",
    "needs-action": "No reply",
    delegated: "Delegated",
  };
  // Card p5-15 (`cal-invite-dav-noreply`): a meeting someone else
  // organizes is answered from here; the answer is saved in the calendar
  // and, where a mail account can, sent to the organizer.
  const canRespond = $derived(event?.canRespond === true && calendar.respondEvent !== undefined);
  let answering = $state(false);
  async function respond(response: EventResponse) {
    if (!event || !calendar.respondEvent || answering) return;
    answering = true;
    error = null;
    const over = refused?.id ?? null;
    try {
      await calendar.respondEvent(event.eventId, response);
      savingOver = over;
      event = await calendar.loadEvent(occurrence.eventId, occurrence.recurrenceId);
    } catch (e) {
      error = String(e);
    } finally {
      answering = false;
    }
  }
  const attendees = $derived(
    (event?.participants ?? []).filter((p) => p.roles.some((r) => ["attendee", "required", "optional"].includes(r))),
  );
</script>

<div class="scrim" role="presentation" onclick={onclose}></div>
<div
  class="popover"
  bind:this={box}
  role="dialog"
  aria-label={occurrence.title || "Event"}
  tabindex="-1"
  style:left="{left}px"
  style:top="{top}px"
  style:width="{WIDTH}px"
  style={colourStyle}
  onkeydown={(e) => {
    if (e.key === "Escape") onclose();
  }}
>
  <div class="head">
    <span class="swatch" aria-hidden="true"></span>
    <h3>{occurrence.title || "(No title)"}</h3>
    <button class="quiet icon-only" aria-label="Close" onclick={onclose}><Icon name="close" size={14} /></button>
  </div>
  <p class="row"><Icon name="clock" size={14} /><span>{when(occurrence)}{occurrence.recurring ? " · repeats" : ""}</span></p>
  {#if occurrence.location}
    <p class="row"><Icon name="info" size={14} /><span>{occurrence.location}</span></p>
  {/if}
  <p class="row"><Icon name="calendar" size={14} /><span>{calendarName}</span></p>
  {#if event?.organizer}
    <p class="row"><Icon name="user" size={14} /><span>{event.organizer} (organiser)</span></p>
  {/if}
  {#if attendees.length > 0}
    <ul class="people">
      {#each attendees as p, i (i)}
        <li><span class="who">{p.name ?? p.email ?? "Unknown"}</span><span class="status">{STATUS[p.status] ?? p.status}</span></li>
      {/each}
    </ul>
  {/if}
  {#if event?.myStatus}
    <p class="mine">Your answer: {STATUS[event.myStatus] ?? event.myStatus}</p>
  {/if}
  {#if refused}
    <div class="refused-line">
      <RefusedAnswer
        {refused}
        saving={savingOver === refused.id}
        ondismiss={() => ondismissrefused?.(refused.id, refused.accountId)}
      />
    </div>
  {/if}
  {#if canRespond}
    <div class="rsvp" role="group" aria-label="Answer">
      <button class="small" disabled={answering} aria-pressed={event?.myStatus === "accepted"} onclick={() => respond("accepted")}
        ><Icon name="check" size={12} />Accept</button
      >
      <button class="small" disabled={answering} aria-pressed={event?.myStatus === "tentative"} onclick={() => respond("tentative")}
        >Tentative</button
      >
      <button class="small" disabled={answering} aria-pressed={event?.myStatus === "declined"} onclick={() => respond("declined")}
        ><Icon name="close" size={12} />Decline</button
      >
    </div>
    {#if event?.noReplyFor}
      <p class="noreply" role="note">
        <Icon name="info" size={13} /><span
          >Your answer can't be sent: no mail account for {event.noReplyFor}. It is saved in your calendar only.</span
        >
      </p>
    {/if}
  {/if}
  {#if occurrence.pending}
    <p class="muted small">Waiting to be sent to the server.</p>
  {/if}
  {#if error}<p class="error small">{error}</p>{/if}
  <div class="actions">
    {#if ondelete}
      <button class="danger" onclick={ondelete} disabled={event !== null && !event.mayDelete}>Delete</button>
      <button class="primary" onclick={onedit}>{event && !event.mayWrite ? "Open" : "Edit"}</button>
    {:else}
      <button class="primary" onclick={onedit}>Open in Calendar</button>
    {/if}
  </div>
</div>

<style>
  .refused-line {
    margin: var(--space-2) 0;
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 15;
  }
  .popover {
    position: fixed;
    z-index: 16;
    box-sizing: border-box;
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    padding: var(--space-5);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    outline: none;
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .swatch {
    flex: none;
    width: 10px;
    height: 10px;
    border-radius: 3px;
    background: var(--c);
  }
  h3 {
    flex: 1;
    margin: 0;
    font-size: var(--text-base);
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  .head button {
    width: var(--control-h-sm);
    height: var(--control-h-sm);
    padding: 0;
    display: grid;
    place-items: center;
  }
  .row {
    display: flex;
    gap: var(--space-3);
    align-items: flex-start;
    margin: 0;
    font-size: var(--text-md);
    color: var(--text-secondary);
  }
  .row :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .people {
    list-style: none;
    margin: 0;
    padding: 0 0 0 var(--space-6);
    font-size: var(--text-sm);
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    max-height: 120px;
    overflow: auto;
  }
  .people li {
    display: flex;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .who {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .status {
    color: var(--text-tertiary);
    flex: none;
  }
  .mine {
    margin: 0;
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
  }
  p.small {
    margin: 0;
    font-size: var(--text-sm);
  }
  .rsvp {
    display: flex;
    gap: var(--space-2);
    flex-wrap: wrap;
  }
  .rsvp button {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    font-size: var(--text-sm);
  }
  .rsvp button[aria-pressed="true"] {
    border-color: var(--accent);
  }
  .noreply {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background: var(--sun-soft);
    border: 1px solid var(--sun-line);
    color: var(--text);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .noreply :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--sun-text);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
</style>
