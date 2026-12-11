<script lang="ts">
  import DateField from "./DateField.svelte";
  import TimeField from "./TimeField.svelte";
  import type { CalendarBridge, Invitation, InvitationResponse } from "../bridge";
  import Icon from "./Icon.svelte";
  import {
    STATUS,
    answerOf,
    appliedLine,
    cancelHint,
    cardLabel,
    cardState,
    changeRows,
    olderHint,
    pillOf,
    removeLabel,
    tagOf,
    updateHint,
  } from "./invitationState";
  import type { RefusedPimChange } from "../bridge/types";
  import RefusedAnswer from "./RefusedAnswer.svelte";
  import { answerFor } from "./refusedPim";
  import { refusedPim } from "./refusedStore.svelte";

  /**
   * A meeting invitation in the reading pane (P3). Nothing is added to a
   * calendar until the user answers (invariant 7); the answer is queued like
   * any other change, and where the shell can schedule, a reply (or a
   * proposal of a new time) goes to the organizer through the mail queue.
   * See "P3: sending invitations and free/busy" in the architecture document.
   */
  let {
    calendar,
    emailId,
    onopenevent,
    ondismissrefused,
    reloadToken = 0,
    onloaded,
    compact = false,
  }: {
    calendar: CalendarBridge;
    emailId: number;
    /** Shows a stored event in the Calendar module; no Open in Calendar without it. */
    onopenevent?: (eventId: number, recurrenceId: string | null) => void;
    /** Dismisses the refused answer shown above the answer buttons (card ux-87); no Dismiss without it. */
    ondismissrefused?: (refused: RefusedPimChange) => void;
    /** Changes when the calendar changed elsewhere: the card reads the invitation again, keeping what it shows (card ux-90). */
    reloadToken?: number;
    /** Called with the invitation each time it is read (null when the message has none). */
    onloaded?: (invitation: Invitation | null) => void;
    /** A cancelled meeting as two rows instead of the full card (message window, card ux-90). */
    compact?: boolean;
  } = $props();

  const ZONE = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  let invitation = $state<Invitation | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let answered = $state<string | null>(null);
  let replied = $state(false);
  let proposing = $state(false);
  let proposed = $state(false);
  /** When an update was applied in this view, for the line that says so (card ux-84). */
  let applied = $state<Date | null>(null);
  /** The cancelled meeting was removed in this view. */
  let removed = $state(false);
  let propSpansMidnight = false;
  let propDate = $state("");
  let propStart = $state("");
  let propEnd = $state("");
  // The last answer to this meeting was refused and rolled back (card ux-87,
  // mockup `mail-invitation-answer-refused`): the organizer was not told.
  const refused = $derived(invitation ? answerFor(refusedPim.items, { uid: invitation.uid, eventId: invitation.eventId }) : null);
  /** The refused answer a new answer is being saved over: "Saving your answer…" until the list changes. */
  let savingOver = $state<number | null>(null);

  async function load() {
    try {
      invitation = await calendar.loadInvitation(emailId, ZONE);
    } catch {
      // A message without a readable invitation is shown as a plain message.
      invitation = null;
    }
    onloaded?.(invitation);
  }

  let firstToken = true;
  $effect(() => {
    void reloadToken;
    if (firstToken) {
      firstToken = false;
      return;
    }
    void load();
  });

  $effect(() => {
    void emailId;
    answered = null;
    replied = false;
    proposing = false;
    proposed = false;
    applied = null;
    removed = false;
    error = null;
    void load();
  });

  async function respond(response: InvitationResponse) {
    busy = true;
    error = null;
    // Update calendar, and the answer the calendar already holds, apply
    // the update and send nothing.
    const before = invitation;
    const applying = before !== null && cardState(before) === "update" && (response === "update" || response === answerOf(before));
    const over = refused?.id ?? null;
    try {
      const result = await calendar.respondInvitation(emailId, response);
      savingOver = over;
      if (applying) applied = new Date();
      else answered = response === "update" ? null : response;
      if (response === "remove") removed = true;
      replied = result.replyQueued;
      await load();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  const two = (n: number) => String(n).padStart(2, "0");
  const dateOf = (d: Date) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
  const timeOf = (d: Date) => `${two(d.getHours())}:${two(d.getMinutes())}`;

  /** Opens the proposal form with the invitation's time, on the viewer's clock. */
  function openProposal(i: Invitation) {
    const s = new Date(i.start ?? Date.now());
    const e = new Date(i.end ?? s.getTime() + 3_600_000);
    propDate = dateOf(s);
    propStart = timeOf(s);
    propEnd = timeOf(e);
    // A meeting that runs past midnight keeps ending on the next day.
    propSpansMidnight = dateOf(e) !== dateOf(s);
    proposing = true;
    error = null;
  }

  async function propose(e: SubmitEvent) {
    e.preventDefault();
    const start = new Date(`${propDate}T${propStart}`).getTime();
    let end = new Date(`${propDate}T${propEnd}`).getTime();
    if (propSpansMidnight && end <= start) end += 86_400_000;
    if (!(end > start)) {
      error = "The proposed end must be after the start. Change the times and try again.";
      return;
    }
    busy = true;
    error = null;
    try {
      await calendar.proposeTime(emailId, start, end);
      proposing = false;
      proposed = true;
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }

  function when(i: Invitation): string {
    if (i.start === null) return "";
    const s = new Date(i.start);
    const day = s.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short", year: "numeric" });
    if (i.allDay) return `${day} · all day`;
    const t = (d: Date) => d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
    return `${day} · ${t(s)}–${t(new Date(i.end ?? i.start))}`;
  }

  const inCalendar = $derived(invitation?.eventId !== null && invitation?.eventId !== undefined);
  const mine = $derived(invitation ? answerOf(invitation) : null);
  const kind = $derived(invitation ? cardState(invitation) : "other");
  /** The current answer is outlined, not filled, where the card compares versions. */
  const outlined = $derived(kind === "update" || applied !== null);

  function openInCalendar(i: Invitation) {
    if (i.eventId === null) return;
    onopenevent?.(i.eventId, i.previous?.firstRecurrenceId ?? null);
  }
</script>

{#if invitation}
  {@const i = invitation}
  {@const start = i.start === null ? null : new Date(i.start)}
  {@const tag = tagOf(i, kind)}
  {@const pill = applied && i.eventId !== null ? { text: `In your calendar${mine ? ` · ${STATUS[mine] ?? mine}` : ""}`, tone: "ok" } : pillOf(i, kind)}
  {#if compact && (kind === "cancelled" || kind === "cancelled-absent")}
    {@const who = i.organizer || "the organiser"}
    <section class="cx" aria-label="Meeting cancelled">
      <div class="cx-row">
        {#if start}
          <span class="cx-date" aria-hidden="true"
            ><span class="dow">{start.toLocaleDateString(undefined, { weekday: "short" })}</span><span class="cx-num">{start.getDate()}</span></span
          >
        {/if}
        <div class="cx-main">
          <h3>{i.title || "(No title)"}<span class="tag x">Cancelled</span></h3>
          <p class="cx-when" title={`${when(i)}${i.location ? ` · ${i.location}` : ""}`}><s>{when(i)}{i.recurring ? " · repeats" : ""}</s>{i.location ? ` · ${i.location}` : ""}</p>
        </div>
        {#if kind === "cancelled"}
          <button class="primary" disabled={busy} onclick={() => void respond("remove")}>{removeLabel(i)}</button>
        {/if}
      </div>
      <p class="cx-status" role="status">
        {#if removed}
          <span class="cx-ok"><Icon name="check" size={12} /></span>Removed from your calendar.
        {:else}
          <span class="cx-x"><Icon name="close" size={12} /></span><span
            ><b>Cancelled by {who}</b>{" · "}{#if kind === "cancelled"}still in your calendar. Removing it sends nothing to {who}.{:else}this meeting is not in your calendar.{/if}</span
          >
        {/if}
      </p>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </section>
  {:else}
  <section class="invite" aria-label={applied ? "Meeting invitation" : cardLabel(kind)}>
    {#if start}
      <span class="date" aria-hidden="true"
        ><span class="dow">{start.toLocaleDateString(undefined, { weekday: "short" })}</span><span class="num">{start.getDate()}</span></span
      >
    {/if}
    <div class="body">
      <h3>{i.title || "(No title)"}{#if tag}<span class="tag" class:x={tag === "Cancelled"}>{tag}</span>{/if}</h3>
      <p class="line" class:gone={i.method === "CANCEL" && kind !== "older"}>{when(i)}{i.recurring ? " · repeats" : ""}</p>
      {#if i.location}<p class="line"><Icon name="info" size={14} />{i.location}</p>{/if}
      {#if i.organizer}<p class="line"><Icon name="user" size={14} />{i.organizer} (organiser){i.attendees > 0 ? ` · ${i.attendees} invited` : ""}</p>{/if}
      {#if removed && kind === "cancelled-absent"}
        <span class="pill neutral"><Icon name="calendar" size={12} />Not in your calendar</span>
      {:else if pill}
        <span class="pill {pill.tone}"
          ><Icon name={pill.tone === "err" ? "close" : pill.tone === "neutral" ? "info" : "calendar"} size={12} />{pill.text}</span
        >
      {/if}
      {#if kind === "update"}
        {@const rows = changeRows(i)}
        {#if rows.length > 0}
          <div class="changes">
            <p class="changes-head">What changed</p>
            <dl>
              {#each rows as row (row.label)}
                <dt>{row.label}</dt>
                <dd aria-label={row.spoken}>
                  {#if row.old !== null}<del>{row.old}</del><span class="arrow" aria-hidden="true">→</span>{/if}<ins>{row.new}</ins>
                </dd>
              {/each}
            </dl>
          </div>
        {/if}
      {/if}
      {#if kind === "older"}
        {#if onopenevent && i.eventId !== null}
          <div class="actions">
            <button onclick={() => openInCalendar(i)}><Icon name="calendar" size={14} />Open in Calendar</button>
          </div>
        {/if}
        <p class="hint">{olderHint(i)}</p>
      {:else if kind === "invitation" || kind === "update"}
        {#if refused}
          <div class="refused-line">
            <RefusedAnswer {refused} saving={savingOver === refused.id} ondismiss={() => ondismissrefused?.(refused)} />
          </div>
        {/if}
        {#if i.canRespond}
          <div class="actions">
            {#if kind === "update"}
              <button class="primary" disabled={busy} onclick={() => void respond("update")}><Icon name="sync" size={14} />Update calendar</button>
            {/if}
            <button
              class:primary={!outlined}
              class:current={outlined && mine === "accepted"}
              aria-pressed={outlined ? mine === "accepted" : undefined}
              disabled={busy}
              onclick={() => void respond("accepted")}><Icon name="check" size={14} />Accept</button
            >
            <button
              class:current={outlined && mine === "tentative"}
              aria-pressed={outlined ? mine === "tentative" : undefined}
              disabled={busy}
              onclick={() => void respond("tentative")}>Tentative</button
            >
            <button disabled={busy} onclick={() => void respond("declined")}><Icon name="close" size={14} />Decline</button>
            {#if calendar.scheduling && i.organizer && i.start !== null && !i.allDay}
              <button class="propose-btn" disabled={busy} onclick={() => openProposal(i)}>Propose new time</button>
            {/if}
          </div>
          {#if proposing}
            <form class="propose" onsubmit={propose} aria-label="Propose a new time">
              <DateField bind:value={propDate} label="Proposed date" required />
              <TimeField bind:value={propStart} label="Proposed start" required />
              <span class="to">to</span>
              <TimeField bind:value={propEnd} label="Proposed end" required />
              <button class="primary" type="submit" disabled={busy}>Send proposal</button>
              <button type="button" onclick={() => (proposing = false)}>Cancel</button>
            </form>
          {/if}
          <p class="hint" role="status">
            {#if applied}
              <span class="applied"><Icon name="check" size={12} />{appliedLine(i, applied)}</span>
            {:else if kind === "update"}
              {updateHint(i)}
            {:else}
              {#if answered}
                {answered === "declined"
                  ? inCalendar ? "Declined." : "Declined; the meeting is not in your calendar."
                  : "Saved to your calendar."}
              {/if}
              {#if proposed}
                Your proposal of a new time was sent to the organiser; it does not change your calendar.
              {/if}
              {#if !calendar.scheduling}
                Your answer is saved in your calendar only. Sending it to the organiser is not available here; reply by mail if they need to know.
              {:else if answered && replied}
                Your answer was sent to the organiser. Works offline: sent when you reconnect.
              {:else if answered}
                Your answer is saved in your calendar; there is no organiser to send it to.
              {:else if !proposed}
                Your answer is saved in your calendar and sent to the organiser.
              {:else}
                Works offline: sent when you reconnect.
              {/if}
            {/if}
          </p>
        {:else}
          <p class="hint">You are not on the list of people invited, or this account has no calendar that can be changed, so NoMailer cannot answer here.</p>
        {/if}
      {:else if kind === "cancelled"}
        <div class="actions">
          <button class="primary" disabled={busy} onclick={() => void respond("remove")}>{removeLabel(i)}</button>
        </div>
        <p class="hint">{cancelHint(i)}</p>
      {:else if kind === "cancelled-locked"}
        <p class="hint">This message cannot change the meeting in your calendar.</p>
      {:else if kind === "cancelled-absent"}
        {#if !removed}<p class="hint">This meeting is not in your calendar.</p>{/if}
      {:else}
        <p class="hint">A calendar message ({i.method.toLowerCase()}); nothing to answer.</p>
      {/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </div>
  </section>
  {/if}
{/if}

<style>
  .cx {
    margin: var(--space-4) 0 0;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
  }
  .cx-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    flex-wrap: wrap;
  }
  .cx-date {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 42px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
  }
  .cx-num {
    font-size: 18px;
    font-weight: var(--weight-strong);
    line-height: 1.1;
  }
  .cx-main {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .cx-main h3 {
    display: flex;
    align-items: center;
    min-width: 0;
    margin: 0;
    font-size: var(--text-base);
  }
  .cx-main .tag {
    margin-left: 8px;
    vertical-align: 0;
  }
  .cx-when {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cx-when s {
    text-decoration-thickness: 1px;
  }
  .cx-row button {
    flex: none;
  }
  .cx-status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 6px 12px;
    border-top: 1px solid var(--line);
    background: var(--surface-sunken);
    border-radius: 0 0 var(--radius-lg) var(--radius-lg);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .cx-x,
  .cx-ok {
    display: inline-flex;
    flex: none;
  }
  .cx-x {
    color: var(--danger);
  }
  .cx-ok {
    color: var(--success);
  }
  .cx-status b {
    color: var(--danger);
    font-weight: 650;
  }
  .cx .error {
    padding: 6px 12px;
  }
  .refused-line {
    margin-top: var(--space-3);
  }
  .invite {
    display: flex;
    gap: var(--space-5);
    margin: var(--space-4) 0 0;
    padding: var(--space-5);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
  }
  .date {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    width: 52px;
    height: 56px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
  }
  .dow {
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    text-transform: uppercase;
    color: var(--accent);
  }
  .num {
    font-size: var(--text-xl);
    font-weight: var(--weight-strong);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }
  h3 {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  .line {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: 0;
    font-size: var(--text-md);
    color: var(--text-secondary);
  }
  .pill {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-2);
    padding: var(--space-1) var(--space-4);
    border-radius: var(--radius-full);
    font-size: var(--text-xs);
    background: var(--sun-soft);
    color: var(--sun-text);
    border: 1px solid var(--sun-line);
  }
  .pill.ok,
  .pill.neutral {
    background: var(--surface-sunken);
    border-color: var(--line);
    color: var(--text-secondary);
  }
  .pill.ok {
    color: var(--success);
  }
  .pill.err {
    background: var(--danger-soft);
    border-color: color-mix(in srgb, var(--danger) 35%, transparent);
    color: var(--danger);
  }
  .tag {
    display: inline-flex;
    align-items: center;
    margin-left: var(--space-3);
    padding: 0 7px;
    border-radius: var(--radius-full);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    vertical-align: 2px;
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .tag.x {
    background: var(--danger-soft);
    color: var(--danger);
  }
  .line.gone {
    text-decoration: line-through;
    color: var(--text-tertiary);
  }
  .changes {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-top: var(--space-2);
  }
  .changes-head {
    margin: 0;
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-tertiary);
  }
  .changes dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 14px;
    margin: 0;
    padding: 10px 12px;
    max-width: 560px;
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    font-size: var(--text-md);
  }
  .changes dt {
    padding-top: 1px;
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    color: var(--text-tertiary);
  }
  .changes dd {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 8px;
    margin: 0;
    color: var(--text);
  }
  .changes del {
    color: var(--text-secondary);
    text-decoration-thickness: 1px;
  }
  .changes .arrow {
    color: var(--text-tertiary);
  }
  .changes ins {
    text-decoration: none;
    font-weight: var(--weight-strong);
  }
  .actions button.current {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
    color: var(--accent-soft-text);
  }
  .applied {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-secondary);
  }
  .applied :global(svg) {
    color: var(--success);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    margin-top: var(--space-3);
  }
  .actions button {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .hint {
    margin: var(--space-2) 0 0;
    max-width: 560px;
    font-size: var(--text-sm);
    line-height: 1.45;
    color: var(--text-secondary);
  }
  .error {
    margin: 0;
    font-size: var(--text-md);
  }
  .propose {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-4);
  }
  .propose .to {
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
</style>
