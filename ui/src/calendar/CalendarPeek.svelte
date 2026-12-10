<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { Account, CoreBridge, Occurrence } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { IS_MAC } from "../lib/shortcuts";
  import AgendaRows from "./AgendaRows.svelte";
  import MiniMonth from "./MiniMonth.svelte";
  import { readAgenda, type AgendaData } from "./agendaData";
  import { addDays, startOfDay } from "./dates";
  import { PEEK_DAYS, dayName, focusRow, laterLine, peekAgenda, shortDate } from "./myDay";

  /**
   * The calendar peek beside the rail's Calendar button (card ux-118,
   * screens md-peek, md-peek-keyboard, md-peek-states): the mini month and
   * Open Calendar on the left, today, the next day and one line for the day
   * after on the right. Read-only, from the local store.
   */
  let {
    bridge,
    accounts,
    anchor,
    keyboard,
    version = 0,
    offline = false,
    lastSync = null,
    onopenevent,
    onopenday,
    onopencalendar,
    onsettings,
    onclose,
    onenter,
    onleave,
  }: {
    bridge: CoreBridge;
    accounts: Account[];
    /** The Calendar button's box: the peek's bottom edge is the button's. */
    anchor: DOMRect;
    /** Opened by a key or a right-click: the focus goes to the next event. */
    keyboard: boolean;
    /** Bumped when a sync changed the store. */
    version?: number;
    offline?: boolean;
    lastSync?: Date | null;
    onopenevent: (o: Occurrence) => void;
    onopenday: (day: Date) => void;
    onopencalendar: () => void;
    onsettings: () => void;
    /** `refocus`: the focus goes back to the Calendar button (Escape). */
    onclose: (refocus: boolean) => void;
    onenter: () => void;
    onleave: () => void;
  } = $props();

  let now = $state(Date.now());
  let data = $state<AgendaData | null>(null);
  let month = $state(startOfDay(Date.now()));
  let box = $state<HTMLDivElement | null>(null);
  let serial = 0;

  async function load() {
    const mine = ++serial;
    now = Date.now();
    const from = startOfDay(now);
    try {
      const read = await readAgenda(bridge, accounts, from, addDays(from, PEEK_DAYS));
      if (mine === serial) data = read;
    } catch {
      if (mine === serial) data = { occurrences: [], anyCalendar: true, styleOf: () => "", calendarName: () => "Calendar" };
    }
  }

  $effect(() => {
    void version;
    void load();
  });

  const agenda = $derived(data ? peekAgenda(data.occurrences, now) : null);
  const today = $derived(startOfDay(now));
  /** The row the keyboard starts on: the event in progress or the next. */
  const stop = $derived.by(() => {
    const first = agenda?.days[0];
    if (!first) return null;
    let at = focusRow(first.rows, now);
    if (at < 0 && first.day.getTime() !== today.getTime()) at = first.rows.findIndex((r) => !r.allDay);
    if (at < 0) at = 0;
    const r = first.rows[at];
    return r ? `${r.o.eventId}/${r.o.recurrenceId ?? ""}` : null;
  });

  onMount(() => {
    const timer = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(timer);
  });

  let focused = false;
  $effect(() => {
    if (!keyboard || focused || data === null || !box) return;
    focused = true;
    void tick().then(() => {
      const row = stop ? box?.querySelector<HTMLElement>(`[data-agenda-row="${stop}"]`) : null;
      (row ?? box?.querySelector<HTMLElement>(".mini button[aria-current='date']") ?? box)?.focus();
    });
  });

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose(true);
      return;
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const rows = [...(box?.querySelectorAll<HTMLElement>("[data-agenda-row]") ?? [])];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    e.preventDefault();
    rows[Math.max(0, Math.min(rows.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
  }

  const syncedAt = $derived(lastSync ? lastSync.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" }) : null);
  const left = $derived(anchor.right + 6);
  const bottom = $derived(Math.max(8, window.innerHeight - anchor.bottom));
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape and the arrow keys for the rows inside) -->
<div
  class="peek"
  data-calendar-peek
  role="dialog"
  aria-label="Calendar: today and the next days"
  tabindex="-1"
  bind:this={box}
  style:left="{left}px"
  style:bottom="{bottom}px"
  onkeydown={keydown}
  onpointerenter={onenter}
  onpointerleave={onleave}
>
  <div class="agenda">
    {#if data === null}
      <p class="empty">Loading…</p>
    {:else if !data.anyCalendar}
      <div class="none">
        <p><b>No calendars yet</b><br />Add an account with a calendar, or subscribe to one, in Settings › Accounts.</p>
        <button onclick={onsettings}>Open Settings</button>
      </div>
    {:else if agenda && agenda.days.length === 0}
      <p class="empty">No events in the next two weeks.</p>
    {:else if agenda}
      {#each agenda.days as d (d.day.getTime())}
        <div class="dh"><span>{dayName(d.day, now)}</span><span>{shortDate(d.day)}</span></div>
        <AgendaRows day={d} {now} styleOf={data.styleOf} {stop} onopen={(o) => onopenevent(o)} />
      {/each}
      {#if agenda.later}
        {@const later = agenda.later}
        <div class="more"><button class="link" onclick={() => onopenday(later.day)}>{laterLine(later.day, later.count)}</button></div>
      {/if}
    {/if}
  </div>
  <div class="side">
    <MiniMonth {month} shown={[]} {today} onpick={(d) => onopenday(d)} onmonth={(m) => (month = m)} />
    <div class="foot">
      <button class="link open" onclick={onopencalendar}><Icon name="external" size={14} />Open Calendar</button>
      <kbd>{IS_MAC ? "⌘2" : "Ctrl+2"}</kbd>
    </div>
    {#if offline}
      <p class="off">Offline{syncedAt ? ` · last synced ${syncedAt}` : ""}</p>
    {/if}
  </div>
</div>

<style>
  .peek {
    position: fixed;
    z-index: 40;
    display: grid;
    grid-template-columns: 232px minmax(0, 1fr);
    width: 540px;
    max-width: calc(100vw - 16px);
    max-height: calc(100vh - 16px);
    box-sizing: border-box;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    background: var(--surface-raised);
    box-shadow: var(--shadow-2);
    color: var(--text);
    outline: none;
  }
  .side {
    grid-column: 1;
    grid-row: 1;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    border-right: 1px solid var(--line);
    background: var(--pane-folders);
  }
  .agenda {
    grid-column: 2;
    grid-row: 1;
    max-height: min(420px, calc(100vh - 32px));
    overflow-y: auto;
    padding: var(--space-2) var(--space-3) 10px;
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: auto;
    padding: var(--space-3) 2px 0;
    border-top: 1px solid var(--line);
  }
  .open {
    gap: 6px;
    font-size: var(--text-sm);
    font-weight: 600;
  }
  kbd {
    padding: 0 var(--space-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    font-size: 11px;
  }
  .dh {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: 10px var(--space-3) var(--space-2);
    font-size: var(--text-xs);
    font-weight: 650;
  }
  .dh span + span {
    color: var(--text-tertiary);
    font-weight: 500;
  }
  .more {
    margin-top: 6px;
    padding: var(--space-3) var(--space-3) 2px;
    border-top: 1px solid var(--line);
    font-size: var(--text-sm);
  }
  .empty {
    margin: 0;
    padding: 14px var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .none {
    padding: 14px var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .none p {
    margin: 0 0 var(--space-3);
  }
  .none b {
    color: var(--text);
  }
  .off {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }
  .off::before {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-tertiary);
    content: "";
  }
</style>
