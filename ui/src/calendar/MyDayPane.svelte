<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { Account, CoreBridge, Occurrence } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { visiblePoll } from "../lib/visiblePoll";
  import { IS_MAC } from "../lib/shortcuts";
  import AgendaRows from "./AgendaRows.svelte";
  import EventPopover from "./EventPopover.svelte";
  import MiniMonth from "./MiniMonth.svelte";
  import { readAgenda, type AgendaData } from "./agendaData";
  import { addDays, sameDay, startOfDay } from "./dates";
  import { MYDAY_MONTH_KEY, dayName, dayRows, focusRow, nextDayLine, readFlag, shortDate, writeFlag, type PeekFrom } from "./myDay";

  /**
   * The My Day pane of Mail (card ux-118, screens md-pane, md-pane-1280,
   * md-pane-900): a collapsible mini month, one day's events with the now
   * line and Join, and a line for the next day. Read-only: a click shows the
   * event's popover (Open in Calendar, the answer buttons), a double-click
   * opens it in Calendar. Docked or over the content: the app decides.
   *
   * As a peek (card ux-128, screens mdp-hover-1280 to mdp-rail-overlay) the
   * same pane is shown over the content without My Day being on: from the
   * My Day button on the right, with a pin where Close is otherwise; from the
   * rail's Calendar button on the left, with Open Calendar only. A press
   * inside holds it (`onhold`); the app owns the hover timing.
   */
  let {
    bridge,
    accounts,
    overlay,
    width,
    version = 0,
    peek = null,
    keyboard = false,
    offline = false,
    lastSync = null,
    onclose,
    onopenevent,
    onopenday,
    onopencalendar,
    onsettings,
    onpin,
    onhold,
    onenter,
    onleave,
  }: {
    bridge: CoreBridge;
    accounts: Account[];
    /** Over the content (a raised surface with a shadow) rather than docked. */
    overlay: boolean;
    width: number;
    /** Bumped when a sync changed the store. */
    version?: number;
    /** Shown as a peek from this button, My Day being off; null for the pane itself. */
    peek?: PeekFrom | null;
    /** A peek opened by a key or a right-click: the focus goes to the event in progress or the next. */
    keyboard?: boolean;
    /** A peek's offline line (screen md-peek-states). */
    offline?: boolean;
    lastSync?: Date | null;
    /** Over the content: Close or Escape; a peek: Escape (the app returns the focus to its button). */
    onclose: () => void;
    onopenevent: (o: Occurrence) => void;
    onopenday: (day: Date) => void;
    onopencalendar: () => void;
    /** A peek with no calendar offers Open Settings. */
    onsettings?: () => void;
    /** The pin of the My Day button's peek: Keep My Day open. */
    onpin?: () => void;
    /** A press inside a peek: it stays until Escape or a click outside. */
    onhold?: () => void;
    onenter?: () => void;
    onleave?: () => void;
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
    // Read again once a minute while the window shows (the clock line and an event that moved).
    return visiblePoll(() => void load(day), 60_000, document);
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
    if (e.key === "Escape" && (overlay || peek)) {
      e.preventDefault();
      e.stopPropagation();
      onclose();
      return;
    }
    // In a peek, Enter on a row opens the event in Calendar (screen mdp-keyboard); a click shows its popover.
    if (peek && e.key === "Enter" && e.target instanceof HTMLElement && e.target.dataset.agendaRow !== undefined) {
      const key = e.target.dataset.agendaRow;
      const r = shownDay?.rows.find((x) => `${x.o.eventId}/${x.o.recurrenceId ?? ""}` === key);
      if (r) {
        e.preventDefault();
        e.stopPropagation();
        onopenevent(r.o);
      }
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
    // The popover opens away from the window's edge: left of the pane, or right of the rail's peek.
    const right = box?.getBoundingClientRect().right ?? r.right;
    popover = { o, anchor: peek === "rail" ? new DOMRect(right, r.top, 0, r.height) : new DOMRect(r.left - 336, r.top, 0, r.height) };
  }

  // A peek opened by a key puts the focus on the event in progress or the next, else on today in the mini month.
  let focused = false;
  $effect(() => {
    if (!keyboard || focused || data === null || !box) return;
    focused = true;
    void tick().then(() => {
      const row = stop ? box?.querySelector<HTMLElement>(`[data-agenda-row="${stop}"]`) : null;
      (row ?? box?.querySelector<HTMLElement>(".mini button[aria-current='date']") ?? box)?.focus();
    });
  });

  const syncedAt = $derived(lastSync ? lastSync.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" }) : null);
  const kbd = (mac: string, other: string) => (IS_MAC ? mac : other);

  const today = $derived(startOfDay(now));
  const title = $derived(sameDay(day, today) ? "Today" : dayName(day, now));
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_no_noninteractive_tabindex (Escape and the arrow keys for the rows inside; a peek takes the focus when it has no row) -->
<aside
  class="myday"
  class:overlay={overlay || peek !== null}
  class:left={peek === "rail"}
  data-myday={peek ? "peek" : overlay ? "overlay" : "dock"}
  data-peek={peek ?? undefined}
  role={peek ? "dialog" : undefined}
  aria-label="My Day"
  tabindex={peek ? -1 : undefined}
  bind:this={box}
  style:width="{width}px"
  onkeydown={keydown}
  onpointerdown={peek ? () => onhold?.() : undefined}
  onpointerenter={peek ? () => onenter?.() : undefined}
  onpointerleave={peek ? () => onleave?.() : undefined}
>
  <div class="top">
    <h2>My Day</h2>
    <button class="quiet icon-only" title="Open Calendar ({kbd('⌘2', 'Ctrl+2')})" aria-label="Open Calendar" onclick={onopencalendar}><Icon name="external" size={14} /></button>
    {#if peek === "button"}
      <button class="quiet icon-only" title="Keep My Day open ({kbd('⇧⌘Y', 'Ctrl+Shift+Y')})" aria-label="Keep My Day open" onclick={() => onpin?.()}><Icon name="pin" size={14} /></button>
    {:else if peek === null}
      <button class="quiet icon-only" title="Close My Day ({kbd('⇧⌘Y', 'Ctrl+Shift+Y')})" aria-label="Close My Day" onclick={onclose}><Icon name="close" size={14} /></button>
    {/if}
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
      {#if peek && onsettings}
        <p class="empty"><button onclick={onsettings}>Open Settings</button></p>
      {/if}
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
  {#if peek && offline}
    <p class="off">Offline{syncedAt ? ` · last synced ${syncedAt}` : ""}</p>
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
    outline: none;
  }
  /* The rail's peek: beside the rail, over the folder pane, under the command bar (screen mdp-rail-overlay). */
  .overlay.left {
    top: var(--commandbar-h);
    right: auto;
    left: 0;
    z-index: 8;
    border-left: 0;
    border-right: 1px solid var(--line);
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
  .off {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    margin: 0;
    padding: 0 14px 10px;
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
