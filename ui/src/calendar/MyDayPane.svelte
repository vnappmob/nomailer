<script lang="ts">
  import { onMount } from "svelte";
  import type { Account, CoreBridge, Occurrence } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { IS_MAC } from "../lib/shortcuts";
  import AgendaRows from "./AgendaRows.svelte";
  import EventPopover from "./EventPopover.svelte";
  import MiniMonth from "./MiniMonth.svelte";
  import { readAgenda, type AgendaData } from "./agendaData";
  import { addDays, sameDay, startOfDay } from "./dates";
  import { MYDAY_MONTH_KEY, dayName, dayRows, focusRow, nextDayLine, readFlag, shortDate, writeFlag } from "./myDay";

  /**
   * The My Day pane of Mail (card ux-118, screens md-pane, md-pane-1280,
   * md-pane-900): a collapsible mini month, one day's events with the now
   * line and Join, and a line for the next day. Read-only: a click shows the
   * event's popover (Open in Calendar, the answer buttons), a double-click
   * opens it in Calendar. Docked or over the content: the app decides.
   */
  let {
    bridge,
    accounts,
    overlay,
    width,
    version = 0,
    onclose,
    onopenevent,
    onopenday,
    onopencalendar,
  }: {
    bridge: CoreBridge;
    accounts: Account[];
    /** Over the content (a raised surface with a shadow) rather than docked. */
    overlay: boolean;
    width: number;
    /** Bumped when a sync changed the store. */
    version?: number;
    onclose: () => void;
    onopenevent: (o: Occurrence) => void;
    onopenday: (day: Date) => void;
    onopencalendar: () => void;
  } = $props();

  let now = $state(Date.now());
  let day = $state(startOfDay(Date.now()));
  let month = $state(startOfDay(Date.now()));
  let monthOpen = $state(readFlag(() => localStorage, MYDAY_MONTH_KEY, true));
  let data = $state<AgendaData | null>(null);
  let popover = $state<{ o: Occurrence; anchor: DOMRect } | null>(null);
  let box = $state<HTMLElement | null>(null);
  let serial = 0;

  async function load(shown: Date) {
    const mine = ++serial;
    now = Date.now();
    try {
      const read = await readAgenda(bridge, accounts, shown, addDays(shown, 2));
      if (mine === serial) data = read;
    } catch {
      if (mine === serial) data = { occurrences: [], anyCalendar: true, styleOf: () => "", calendarName: () => "Calendar" };
    }
  }

  $effect(() => {
    void version;
    void load(day);
  });

  onMount(() => {
    const timer = setInterval(() => void load(day), 60_000);
    return () => clearInterval(timer);
  });

  const shownDay = $derived(data ? dayRows(data.occurrences, day, now) : null);
  const nextDay = $derived(data ? dayRows(data.occurrences, addDays(day, 1), now) : null);
  const stop = $derived.by(() => {
    if (!shownDay) return null;
    let at = focusRow(shownDay.rows, now);
    if (at < 0) at = 0;
    const r = shownDay.rows[at];
    return r ? `${r.o.eventId}/${r.o.recurrenceId ?? ""}` : null;
  });

  function setDay(d: Date) {
    day = startOfDay(d);
    if (d.getMonth() !== month.getMonth() || d.getFullYear() !== month.getFullYear()) month = startOfDay(new Date(d.getFullYear(), d.getMonth(), 1));
    popover = null;
  }

  function toggleMonth() {
    monthOpen = !monthOpen;
    writeFlag(() => localStorage, MYDAY_MONTH_KEY, monthOpen);
  }

  function keydown(e: KeyboardEvent) {
    // The event popover handles its own keys, Escape included.
    if (e.target instanceof Element && e.target.closest(".popover")) return;
    if (e.key === "Escape" && overlay) {
      e.preventDefault();
      e.stopPropagation();
      onclose();
      return;
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const rows = [...(box?.querySelectorAll<HTMLElement>("[data-agenda-row]") ?? [])];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    e.preventDefault();
    rows[Math.max(0, Math.min(rows.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
  }

  function open(o: Occurrence, el: HTMLElement) {
    const r = el.getBoundingClientRect();
    // The popover opens to the left of the pane.
    popover = { o, anchor: new DOMRect(r.left - 336, r.top, 0, r.height) };
  }

  const today = $derived(startOfDay(now));
  const title = $derived(sameDay(day, today) ? "Today" : dayName(day, now));
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape and the arrow keys for the rows inside) -->
<aside class="myday" class:overlay data-myday={overlay ? "overlay" : "dock"} aria-label="My Day" bind:this={box} style:width="{width}px" onkeydown={keydown}>
  <div class="top">
    <h2>My Day</h2>
    <button class="quiet icon-only" title="Open Calendar ({IS_MAC ? '⌘2' : 'Ctrl+2'})" aria-label="Open Calendar" onclick={onopencalendar}><Icon name="external" size={14} /></button>
    <button class="quiet icon-only" title="Close My Day ({IS_MAC ? '⇧⌘Y' : 'Ctrl+Shift+Y'})" aria-label="Close My Day" onclick={onclose}><Icon name="close" size={14} /></button>
  </div>
  <div class="month">
    {#if monthOpen}
      <MiniMonth {month} shown={[day]} {today} onpick={setDay} onmonth={(m) => (month = m)}>
        {#snippet lead()}
          <button class="quiet icon-only twisty open" aria-expanded="true" aria-label="Hide the month" title="Hide the month" onclick={toggleMonth}
            ><Icon name="chevronDown" size={12} /></button
          >
        {/snippet}
      </MiniMonth>
    {:else}
      <button class="quiet twisty" aria-expanded="false" title="Show the month" onclick={toggleMonth}
        ><Icon name="chevronRight" size={12} />{month.toLocaleDateString("en-GB", { month: "long", year: "numeric" })}</button
      >
    {/if}
  </div>
  <div class="dayh">
    <b>{title}</b><span>{shortDate(day)}</span>
    <span class="nav">
      <button class="quiet icon-only" aria-label="Previous day" onclick={() => setDay(addDays(day, -1))}><span class="flip"><Icon name="chevronRight" size={14} /></span></button>
      <button class="quiet icon-only" aria-label="Next day" onclick={() => setDay(addDays(day, 1))}><Icon name="chevronRight" size={14} /></button>
    </span>
  </div>
  <div class="list">
    {#if data && !data.anyCalendar}
      <p class="empty"><b>No calendars yet</b><br />Add an account with a calendar, or subscribe to one, in Settings › Accounts.</p>
    {:else if shownDay && shownDay.rows.length === 0}
      <p class="empty">No events.</p>
    {:else if shownDay && data}
      <AgendaRows
        day={shownDay}
        {now}
        styleOf={data.styleOf}
        {stop}
        join
        onopen={open}
        ondblopen={(o) => onopenevent(o)}
        onjoin={(url) => void bridge.openLink(url).catch(() => {})}
      />
    {/if}
  </div>
  {#if nextDay}
    {@const next = nextDay}
    <div class="tmw"><button class="link" onclick={() => onopenday(next.day)}>{nextDayLine(next, now)}</button></div>
  {/if}
  {#if popover && data}
    {@const p = popover}
    <EventPopover
      calendar={bridge.calendar}
      occurrence={p.o}
      anchor={p.anchor}
      calendarName={data.calendarName(p.o)}
      colourStyle={data.styleOf(p.o)}
      onedit={() => {
        // `p` follows `popover`: keep the occurrence before closing it.
        const o = p.o;
        popover = null;
        onopenevent(o);
      }}
      onclose={() => (popover = null)}
    />
  {/if}
</aside>

<style>
  .myday {
    display: flex;
    flex-direction: column;
    flex: none;
    min-height: 0;
    box-sizing: border-box;
    overflow: hidden;
    border-left: 1px solid var(--line);
    background: var(--pane-folders);
    --agenda-time: 40px;
  }
  /* Docked: the last column of the mail shell, full height. */
  .myday:not(.overlay) {
    grid-column: -2;
    grid-row: 1 / -1;
  }
  .overlay {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    z-index: 7;
    background: var(--surface-raised);
    box-shadow: var(--shadow-2);
  }
  .top {
    display: flex;
    flex: none;
    align-items: center;
    gap: 2px;
    height: 44px;
    padding: 0 var(--space-3) 0 14px;
  }
  h2 {
    margin: 0 auto 0 0;
    font-size: var(--text-lg);
    font-weight: 650;
  }
  .icon-only {
    width: 28px;
    min-height: 28px;
    padding: 0;
  }
  .month {
    flex: none;
    /* The mini month keeps its own side padding; the closed twisty takes the same inset. */
    padding: 0 0 var(--space-3);
    border-bottom: 1px solid var(--line);
  }
  .twisty {
    gap: calc(var(--space-1) + 2px);
    min-height: 24px;
    /* Its chevron lines up with the open one, centred in 16 px (below). */
    padding: 0 var(--space-2) 0 calc(var(--space-4) + 2px);
    color: var(--text);
    font-size: var(--text-md);
    font-weight: 600;
  }
  .twisty :global(.icon) {
    color: var(--text-tertiary);
  }
  /* The month row sits where the closed twisty does, right under the header (screen md-pane). */
  .month :global(.mini) {
    padding-top: 0;
  }
  /* Open: the twisty is the first control of the mini month's header row (card ux-125, screen md-pane). */
  .twisty.open {
    width: 16px;
    min-height: 0;
    height: var(--control-h-sm);
    padding: 0;
    justify-content: center;
  }
  .flip {
    display: inline-flex;
    transform: scaleX(-1);
  }
  .dayh {
    display: flex;
    flex: none;
    align-items: baseline;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-3) 6px 14px;
  }
  .dayh b {
    font-size: var(--text-md);
    font-weight: 650;
  }
  .dayh > span:not(.nav) {
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }
  .nav {
    display: inline-flex;
    align-self: center;
    margin-left: auto;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 6px;
  }
  .empty {
    margin: 0;
    padding: 6px var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .empty b {
    color: var(--text);
  }
  .tmw {
    flex: none;
    padding: 10px 14px;
    border-top: 1px solid var(--line);
    font-size: var(--text-sm);
  }
  .tmw .link {
    font-size: var(--text-sm);
  }
</style>
