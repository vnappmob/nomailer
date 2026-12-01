<script lang="ts">
  import DateField from "./DateField.svelte";
  import TimeField from "./TimeField.svelte";
  import type { CalendarBridge, Invitation, InvitationResponse } from "../bridge";
  import Icon from "./Icon.svelte";

  /**
   * A meeting invitation in the reading pane (P3). Nothing is added to a
   * calendar until the user answers (invariant 7); the answer is queued like
   * any other change, and where the shell can schedule, a reply (or a
   * proposal of a new time) goes to the organizer through the mail queue.
   * See "P3: sending invitations and free/busy" in the architecture document.
   */
  let { calendar, emailId }: { calendar: CalendarBridge; emailId: number } = $props();

  const ZONE = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  let invitation = $state<Invitation | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let answered = $state<string | null>(null);
  let replied = $state(false);
  let proposing = $state(false);
  let proposed = $state(false);
  let propSpansMidnight = false;
  let propDate = $state("");
  let propStart = $state("");
  let propEnd = $state("");

  async function load() {
    try {
      invitation = await calendar.loadInvitation(emailId, ZONE);
    } catch {
      // A message without a readable invitation is shown as a plain message.
      invitation = null;
    }
  }

  $effect(() => {
    void emailId;
    answered = null;
    replied = false;
    proposing = false;
    proposed = false;
    error = null;
    void load();
  });

  const STATUS: Record<string, string> = {
    accepted: "Accepted",
    tentative: "Tentatively accepted",
    declined: "Declined",
  };

  async function respond(response: InvitationResponse) {
    busy = true;
    error = null;
    try {
      const result = await calendar.respondInvitation(emailId, response);
      answered = response;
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
  const mine = $derived(invitation?.myStatus && invitation.myStatus !== "needs-action" ? invitation.myStatus : null);
</script>

{#if invitation}
  {@const i = invitation}
  {@const start = i.start === null ? null : new Date(i.start)}
  <section class="invite" aria-label="Meeting invitation">
    {#if start}
      <span class="date" aria-hidden="true"
        ><span class="dow">{start.toLocaleDateString(undefined, { weekday: "short" })}</span><span class="num">{start.getDate()}</span></span
      >
    {/if}
    <div class="body">
      <h3>{i.method === "CANCEL" ? "Cancelled: " : ""}{i.title || "(No title)"}</h3>
      <p class="line">{when(i)}{i.recurring ? " · repeats" : ""}</p>
      {#if i.location}<p class="line"><Icon name="info" size={14} />{i.location}</p>{/if}
      {#if i.organizer}<p class="line"><Icon name="user" size={14} />{i.organizer} (organiser){i.attendees > 0 ? ` · ${i.attendees} invited` : ""}</p>{/if}
      {#if i.method === "REQUEST"}
        <span class="pill" class:in={inCalendar}
          ><Icon name="calendar" size={12} />{inCalendar ? `In your calendar${mine ? ` · ${STATUS[mine] ?? mine}` : ""}` : "Not in your calendar yet"}</span
        >
        {#if i.canRespond}
          <div class="actions">
            <button class="primary" disabled={busy} onclick={() => void respond("accepted")}><Icon name="check" size={14} />Accept</button>
            <button disabled={busy} onclick={() => void respond("tentative")}>Tentative</button>
            <button disabled={busy} onclick={() => void respond("declined")}><Icon name="close" size={14} />Decline</button>
            {#if calendar.scheduling && i.organizer && i.start !== null && !i.allDay}
              <button disabled={busy} onclick={() => openProposal(i)}>Propose new time</button>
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
          </p>
        {:else}
          <p class="hint">You are not on the list of people invited, or this account has no calendar that can be changed, so NoMailer cannot answer here.</p>
        {/if}
      {:else if i.method === "CANCEL"}
        {#if inCalendar}
          <div class="actions">
            <button class="primary" disabled={busy} onclick={() => void respond("remove")}>Remove from calendar</button>
          </div>
        {:else}
          <p class="hint">This meeting is not in your calendar.</p>
        {/if}
      {:else}
        <p class="hint">A calendar message ({i.method.toLowerCase()}); nothing to answer.</p>
      {/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </div>
  </section>
{/if}

<style>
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
  .pill.in {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    border-color: transparent;
  }
  .actions {
    display: flex;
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
    font-size: var(--text-sm);
    color: var(--text-tertiary);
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
