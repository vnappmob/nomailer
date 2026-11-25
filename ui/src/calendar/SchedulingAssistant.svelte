<script lang="ts">
  import type { Availability, CalendarBridge } from "../bridge";
  import type { WorkHours } from "./dates";
  import { FIRST_HOUR, LAST_HOUR, blocks, conflicts, mergeBusy, place, slotAt } from "./schedule";

  /**
   * The scheduling assistant below the attendees in the event editor: one
   * row per person for one day, an "All attendees" row, the event's slot
   * outlined, previous and next day. Free/busy of other people is a read
   * from the server; the user's own row comes from the local store. Nothing
   * is stored. See "P3: sending invitations and free/busy" in the
   * architecture document.
   */
  let {
    calendar,
    accountId,
    eventId,
    people,
    start,
    end,
    viewerZone,
    workHours,
    onpick,
  }: {
    calendar: CalendarBridge;
    accountId: number;
    /** The event being edited, left out of the user's own row; null for a new one. */
    eventId: number | null;
    /** Organizer first, then attendees. */
    people: { email: string; name: string | null; role: string }[];
    /** The event's slot, as instants (milliseconds). */
    start: number;
    end: number;
    viewerZone: string;
    workHours: WorkHours;
    /** The user clicked a slot: the new start (milliseconds); the length is kept. */
    onpick: (start: number) => void;
  } = $props();

  function dayOf(t: number): number {
    const d = new Date(t);
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  }

  let offset = $state(0);
  // The day follows the event until the user steps to another day.
  const day = $derived.by(() => {
    const d = new Date(dayOf(start));
    d.setDate(d.getDate() + offset);
    return d.getTime();
  });
  let found = $state<Map<string, Availability>>(new Map());
  let loading = $state(false);
  let failed = $state(false);
  let asked = 0;

  const addresses = $derived(people.map((p) => p.email.toLowerCase()));
  const key = $derived(`${day}|${addresses.join(",")}`);

  $effect(() => {
    void key;
    void lookup();
  });

  // At most one lookup at a time: a newer one makes the older answer stale.
  async function lookup() {
    const mine = ++asked;
    const list = addresses;
    if (list.length === 0) return;
    loading = true;
    failed = false;
    const from = Math.floor(day / 1000);
    const next = new Date(day);
    next.setDate(next.getDate() + 1);
    try {
      const until = Math.floor(next.getTime() / 1000);
      const answer = await calendar.lookupAvailability(accountId, list, from, until, viewerZone, eventId);
      if (mine !== asked) return;
      found = new Map(answer.map((a) => [a.email.toLowerCase(), a]));
    } catch {
      if (mine !== asked) return;
      found = new Map();
      failed = true;
    } finally {
      if (mine === asked) loading = false;
    }
  }

  const rows = $derived(
    people.map((p) => {
      const a = found.get(p.email.toLowerCase());
      return { ...p, available: a?.available ?? false, known: a !== undefined, busy: a?.busy ?? [] };
    }),
  );
  const merged = $derived(mergeBusy(rows.filter((r) => r.available).map((r) => r.busy)));
  const slot = $derived(place(start, end, day));
  const clash = $derived(conflicts(merged, start, end));

  const hours = Array.from({ length: LAST_HOUR - FIRST_HOUR }, (_, i) => FIRST_HOUR + i);
  const span = LAST_HOUR - FIRST_HOUR;

  const offHours = $derived.by(() => {
    const weekday = new Date(day).getDay();
    if (!workHours.days.includes(weekday)) return [{ left: 0, width: 1 }];
    const a = Math.max(0, Math.min(1, (workHours.start / 60 - FIRST_HOUR) / span));
    const b = Math.max(0, Math.min(1, (workHours.end / 60 - FIRST_HOUR) / span));
    return [
      { left: 0, width: a },
      { left: b, width: 1 - b },
    ].filter((x) => x.width > 0);
  });

  const dayLabel = $derived(new Date(day).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "long" }));

  function pick(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const at = slotAt((e.clientX - box.left) / box.width, day);
    // The event moves to the shown day, which it then follows again.
    offset = 0;
    onpick(at);
  }

  function pickKey(e: KeyboardEvent) {
    // Arrow keys move the event by half an hour on the shown day.
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    offset = 0;
    onpick(start + (e.key === "ArrowRight" ? 1 : -1) * 30 * 60_000);
  }

  const pct = (x: number) => `${(x * 100).toFixed(3)}%`;
  const LABEL: Record<string, string> = { organizer: "Organiser", required: "Required", optional: "Optional", room: "Room" };
</script>

<section class="assistant" aria-label="Scheduling assistant">
  <header>
    <strong>Scheduling assistant</strong>
    <button type="button" class="icon" aria-label="Previous day" onclick={() => (offset -= 1)}>‹</button>
    <span class="day">{dayLabel}</span>
    <button type="button" class="icon" aria-label="Next day" onclick={() => (offset += 1)}>›</button>
    <span class="status" role="status">
      {#if loading}Looking up free/busy…{:else if failed}Free/busy could not be looked up.{:else if clash}The event overlaps busy time.{/if}
    </span>
    <span class="legend" aria-hidden="true">
      <span><i class="busy"></i>Busy</span>
      <span><i class="tentative"></i>Tentative</span>
      <span><i class="unavailable"></i>Out of office</span>
      <span><i class="none"></i>No information</span>
    </span>
  </header>
  <div class="table">
    <div class="name"></div>
    <div class="track scale" aria-hidden="true">
      {#each hours as h (h)}<span style="left: {pct((h - FIRST_HOUR) / span)}">{String(h).padStart(2, "0")}:00</span>{/each}
    </div>

    <div class="name all">All attendees</div>
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="track"
      role="slider"
      tabindex="0"
      aria-label="Event time; click a free slot or use the arrow keys to move the event"
      aria-valuemin={FIRST_HOUR}
      aria-valuemax={LAST_HOUR}
      aria-valuenow={new Date(start).getHours()}
      onclick={pick}
      onkeydown={pickKey}
    >
      {#each offHours as o, i (i)}<span class="off" style="left: {pct(o.left)}; width: {pct(o.width)}"></span>{/each}
      {#each blocks(merged, day) as b, i (i)}<span class="block merged {b.status}" style="left: {pct(b.left)}; width: {pct(b.width)}"></span>{/each}
      {#if slot}<span class="slot" style="left: {pct(slot.left)}; width: {pct(slot.width)}"></span>{/if}
    </div>

    {#each rows as r (r.email)}
      <div class="name" title={r.email}>
        <span class="who">{r.name ?? r.email}</span>
        <span class="role">{LABEL[r.role] ?? r.role}</span>
      </div>
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="track" class:unknown={r.known && !r.available} onclick={pick}>
        {#each offHours as o, i (i)}<span class="off" style="left: {pct(o.left)}; width: {pct(o.width)}"></span>{/each}
        {#if r.known && !r.available}
          <span class="na">Free/busy not available from this server</span>
        {:else}
          {#each blocks(r.busy, day) as b, i (i)}<span class="block {b.status}" style="left: {pct(b.left)}; width: {pct(b.width)}"></span>{/each}
        {/if}
        {#if slot}<span class="slot" style="left: {pct(slot.left)}; width: {pct(slot.width)}"></span>{/if}
      </div>
    {/each}
  </div>
</section>

<style>
  .assistant {
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    background: var(--surface-sunken);
    font-size: var(--text-md);
    flex-wrap: wrap;
  }
  .icon {
    min-width: 0;
    padding: 0 var(--space-2);
  }
  .status {
    flex: 1;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .legend {
    display: flex;
    gap: var(--space-4);
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .legend span {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .legend i {
    display: inline-block;
    width: 14px;
    height: 8px;
    border-radius: 2px;
  }
  .table {
    display: grid;
    grid-template-columns: minmax(9rem, 14rem) 1fr;
  }
  .name {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0 var(--space-4);
    min-height: 2rem;
    font-size: var(--text-sm);
    border-top: 1px solid var(--line);
    min-width: 0;
  }
  .name.all {
    font-weight: var(--weight-strong);
  }
  .who {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .role {
    color: var(--text-tertiary);
  }
  .track {
    position: relative;
    min-height: 2rem;
    border-top: 1px solid var(--line);
    border-left: 1px solid var(--line);
    cursor: pointer;
    overflow: hidden;
  }
  .track:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .scale {
    cursor: default;
    min-height: 1.5rem;
  }
  .scale span {
    position: absolute;
    top: 4px;
    padding-left: 4px;
    font-size: var(--text-xs, 11px);
    color: var(--text-tertiary);
  }
  .off {
    position: absolute;
    top: 0;
    bottom: 0;
    background: var(--off-hours);
  }
  .block {
    position: absolute;
    top: 25%;
    height: 50%;
    border-radius: 3px;
  }
  .busy,
  .block.confirmed {
    background: var(--cal-2);
  }
  .tentative,
  .block.tentative {
    background: repeating-linear-gradient(135deg, var(--cal-2) 0 3px, var(--cal-2-soft) 3px 6px);
    box-shadow: inset 0 0 0 1px var(--cal-2);
  }
  .unavailable,
  .block.unavailable {
    background: var(--danger);
  }
  .block.merged.confirmed {
    background: var(--cal-8);
  }
  .none,
  .track.unknown {
    background: repeating-linear-gradient(135deg, var(--line) 0 2px, transparent 2px 7px);
  }
  .na {
    position: absolute;
    left: var(--space-4);
    top: 50%;
    transform: translateY(-50%);
    padding: 0 var(--space-3);
    border-radius: var(--radius-full);
    background: var(--surface);
    border: 1px solid var(--line);
    font-size: var(--text-sm);
    color: var(--text-secondary);
    white-space: nowrap;
  }
  .slot {
    position: absolute;
    top: 0;
    bottom: 0;
    border-left: 2px solid var(--accent);
    border-right: 2px solid var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    pointer-events: none;
  }
</style>
