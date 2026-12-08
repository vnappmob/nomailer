<script lang="ts">
  import { onMount } from "svelte";
  import type { Occurrence } from "../bridge";
  import { DAY_MS, isAllDayLike, layoutDay, minutesInto, onDay, sameDay, type WorkHours } from "./dates";

  /**
   * The day, work week and week views: an all-day row over a time grid with
   * one column per day, off-hours shading and the current-time line. Events
   * that overlap share the column. Dragging an event moves it in steps of 15
   * minutes, and to another day; a double-click on an empty slot creates one.
   */
  let {
    days,
    occurrences,
    now,
    workHours,
    selectedKey,
    keyOf,
    styleOf,
    accountOf,
    canMove,
    onselect,
    onopen,
    onmenu,
    oncreate,
    onmove,
  }: {
    days: Date[];
    occurrences: Occurrence[];
    now: number;
    workHours: WorkHours;
    selectedKey: string | null;
    keyOf: (o: Occurrence) => string;
    /** The custom properties (`--c`, `--c-soft`, `--c-text`) of the event's calendar. */
    styleOf: (o: Occurrence) => string;
    /** With several accounts on the grid (D50): the event's account, shown on a line of its own. */
    accountOf?: (o: Occurrence) => { name: string; style: string } | null;
    canMove: (o: Occurrence) => boolean;
    onselect: (o: Occurrence, anchor: HTMLElement) => void;
    onopen: (o: Occurrence) => void;
    oncreate: (start: Date, end: Date, allDay: boolean) => void;
    onmove: (o: Occurrence, deltaSeconds: number) => void;
    /** Opens the event's context menu at a point (right-click, Shift+F10 or the Menu key; card ux-112). */
    onmenu?: (o: Occurrence, x: number, y: number) => void;
  } = $props();

  /** The context menu of an event: at the pointer, or under the event when a key opened it. */
  function menuAt(e: MouseEvent | KeyboardEvent, o: Occurrence) {
    if (!onmenu) return;
    e.preventDefault();
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    if (e instanceof MouseEvent && e.type === "contextmenu") onmenu(o, e.clientX, e.clientY);
    else onmenu(o, box.left, box.bottom);
  }
  const menuKey = (e: KeyboardEvent) => e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey);

  const HOUR = 48;
  const SNAP = 15;
  let scroller = $state<HTMLDivElement | null>(null);
  let columnsEl = $state<HTMLDivElement | null>(null);

  const timed = $derived(occurrences.filter((o) => !isAllDayLike(o)));
  const allDay = $derived(
    occurrences
      .filter(isAllDayLike)
      .map((o) => {
        const first = days.findIndex((d) => onDay(o, d));
        let last = first;
        for (let next = days[last + 1]; next && onDay(o, next); next = days[last + 1]) last++;
        return { o, first, last };
      })
      .filter((x) => x.first !== -1),
  );
  const perDay = $derived(days.map((d) => layoutDay(timed.filter((o) => onDay(o, d)), d)));
  const todayIndex = $derived(days.findIndex((d) => sameDay(d, new Date(now))));
  const hours = Array.from({ length: 24 }, (_, h) => h);

  onMount(() => {
    // Open at the start of the working day, as Outlook does.
    if (scroller) scroller.scrollTop = Math.max(0, (workHours.start / 60 - 0.5) * HOUR);
  });

  function label(h: number): string {
    return new Date(2000, 0, 1, h).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  function time(t: number): string {
    return new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  // ---- dragging -------------------------------------------------------------

  let drag = $state<{ key: string; o: Occurrence; x: number; y: number; dx: number; dy: number; moved: boolean } | null>(
    null,
  );
  const dragMinutes = $derived(drag ? Math.round(drag.dy / HOUR * 60 / SNAP) * SNAP : 0);
  const dragDays = $derived.by(() => {
    if (!drag || !columnsEl) return 0;
    const width = columnsEl.clientWidth / days.length;
    return Math.round(drag.dx / width);
  });

  function down(e: PointerEvent, o: Occurrence) {
    if (e.button !== 0) return;
    drag = { key: keyOf(o), o, x: e.clientX, y: e.clientY, dx: 0, dy: 0, moved: false };
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      // A pointer the browser no longer tracks; the drag still ends on pointerup.
    }
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    const dx = e.clientX - drag.x;
    const dy = e.clientY - drag.y;
    const moved = drag.moved || Math.abs(dx) > 4 || Math.abs(dy) > 4;
    drag = { ...drag, dx, dy, moved: moved && canMove(drag.o) };
  }

  function up(e: PointerEvent, o: Occurrence) {
    const d = drag;
    // Read the offsets before the drag ends; they are derived from it.
    const minutes = dragMinutes;
    const shiftDays = dragDays;
    drag = null;
    if (!d) return;
    if (!d.moved) {
      onselect(o, e.currentTarget as HTMLElement);
      return;
    }
    const delta = shiftDays * 86_400 + minutes * 60;
    if (delta !== 0) onmove(o, delta);
  }

  function slotCreate(e: MouseEvent, day: Date) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const minutes = Math.floor(((e.clientY - box.top) / HOUR) * 2) * 30;
    const start = new Date(day);
    start.setMinutes(minutes);
    oncreate(start, new Date(start.getTime() + 30 * 60_000), false);
  }

  function allDayCreate(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const i = Math.min(days.length - 1, Math.max(0, Math.floor(((e.clientX - box.left) / box.width) * days.length)));
    const day = days[i];
    if (day) oncreate(day, new Date(day.getTime() + DAY_MS), true);
  }

  function offHours(day: Date): { top: number; height: number }[] {
    if (!workHours.days.includes(day.getDay())) return [{ top: 0, height: 24 * HOUR }];
    return [
      { top: 0, height: (workHours.start / 60) * HOUR },
      { top: (workHours.end / 60) * HOUR, height: (24 - workHours.end / 60) * HOUR },
    ];
  }
</script>

<div class="grid" style:--days={days.length}>
  <div class="head">
    <span class="gutter"></span>
    {#each days as day, i (day.getTime())}
      <span class="dayhead" class:today={i === todayIndex}
        ><span class="dow">{day.toLocaleDateString(undefined, { weekday: "short" })}</span>
        <span class="num">{day.getDate()}</span></span
      >
    {/each}
  </div>
  <div class="allday">
    <span class="gutter label">all day</span>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="allday-items" ondblclick={(e) => e.target === e.currentTarget && allDayCreate(e)}>
      {#each allDay as a (keyOf(a.o))}
        <button
          class="event allday-event"
          class:selected={selectedKey === keyOf(a.o)}
          class:tentative={a.o.myStatus === "tentative" || a.o.showAs === "tentative"}
          class:free={a.o.showAs === "free"}
          class:cancelled={a.o.status === "cancelled"}
          style={styleOf(a.o)}
          style:grid-column="{a.first + 1} / {a.last + 2}"
          title={a.o.title}
          onclick={(e) => onselect(a.o, e.currentTarget)}
          oncontextmenu={(e) => menuAt(e, a.o)}
          onkeydown={(e) => menuKey(e) && menuAt(e, a.o)}
          ondblclick={() => onopen(a.o)}><span class="title">{#if a.o.private}<span class="lock" aria-label="Private" title="Private">🔒︎</span>{/if}{a.o.title || "(No title)"}</span></button
        >
      {/each}
    </div>
  </div>
  <div class="scroll" bind:this={scroller}>
    <div class="body" style:height="{24 * HOUR}px">
      <div class="gutter hours">
        {#each hours as h (h)}
          {#if h > 0}<span class="hour" style:top="{h * HOUR}px">{label(h)}</span>{/if}
        {/each}
      </div>
      <div class="columns" bind:this={columnsEl}>
        {#each days as day, i (day.getTime())}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="column" ondblclick={(e) => e.target === e.currentTarget && slotCreate(e, day)}>
            {#each offHours(day) as band, b (b)}
              <span class="off" style:top="{band.top}px" style:height="{band.height}px"></span>
            {/each}
            {#each hours as h (h)}
              <span class="line" style:top="{h * HOUR}px"></span>
            {/each}
            {#each perDay[i] as p (keyOf(p.item))}
              {@const o = p.item}
              {@const key = keyOf(o)}
              {@const dragging = drag?.key === key && drag.moved}
              {@const height = ((p.bottom - p.top) / 60) * HOUR}
              <button
                class="event timed"
                class:selected={selectedKey === key}
                class:dragging
                class:tentative={o.myStatus === "tentative" || o.showAs === "tentative"}
          class:free={o.showAs === "free"}
                class:cancelled={o.status === "cancelled"}
                class:pending={o.pending}
                style={styleOf(o)}
                style:top="{(p.top / 60) * HOUR}px"
                style:height="{height - 2}px"
                style:left="calc({(p.column / p.columns) * 100}% + 2px)"
                style:width="calc({100 / p.columns}% - 4px)"
                style:transform={dragging ? `translate(calc(${dragDays} * 100% * ${p.columns}), ${(dragMinutes / 60) * HOUR}px)` : undefined}
                title="{o.title} · {time(o.start)}–{time(o.end)}{o.location ? ` · ${o.location}` : ''}"
                onpointerdown={(e) => down(e, o)}
                onpointermove={move}
                onpointerup={(e) => up(e, o)}
                onpointercancel={() => (drag = null)}
                ondblclick={() => onopen(o)}
                oncontextmenu={(e) => menuAt(e, o)}
                onkeydown={(e) => {
                  if (e.key === "Enter") onopen(o);
                  else if (menuKey(e)) menuAt(e, o);
                }}
              >
                <span class="title">{#if o.private}<span class="lock" aria-label="Private" title="Private">🔒︎</span>{/if}{o.title || "(No title)"}</span>
                {#if height >= 36}
                  <span class="meta">{time(o.start)}–{time(o.end)}{o.location ? ` · ${o.location}` : ""}</span>
                {/if}
                {#if height >= 54}
                  {@const acct = accountOf?.(o)}
                  {#if acct}<span class="meta acct" style={acct.style}><span class="acct-dot" aria-hidden="true"></span>{acct.name}</span>{/if}
                {/if}
              </button>
            {/each}
            {#if i === todayIndex}
              <span class="now" style:top="{(minutesInto(now, day) / 60) * HOUR}px" aria-hidden="true"></span>
            {/if}
          </div>
        {/each}
      </div>
    </div>
  </div>
</div>

<style>
  .grid {
    display: grid;
    grid-template-rows: auto auto 1fr;
    height: 100%;
    min-height: 0;
    background: var(--surface);
    --gutter: 64px;
  }
  .head,
  .allday {
    display: grid;
    grid-template-columns: var(--gutter) 1fr;
    border-bottom: 1px solid var(--line);
  }
  .head {
    grid-template-columns: var(--gutter) repeat(var(--days), 1fr);
  }
  .gutter {
    width: var(--gutter);
  }
  .label {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    padding: var(--space-3) var(--space-3) 0;
  }
  .dayhead {
    padding: var(--space-3) var(--space-4);
    border-left: 1px solid var(--line);
    font-size: var(--text-md);
    color: var(--text-secondary);
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
  }
  .dayhead .num {
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .dayhead.today .dow {
    color: var(--accent);
    font-weight: var(--weight-strong);
  }
  .dayhead.today .num {
    background: var(--accent);
    color: var(--accent-text);
    border-radius: var(--radius-full);
    padding: 0 var(--space-3);
  }
  .allday-items {
    display: grid;
    grid-template-columns: repeat(var(--days), 1fr);
    grid-auto-flow: row dense;
    grid-auto-rows: minmax(24px, auto);
    min-height: 30px;
    max-height: 96px;
    overflow: auto;
    background-image: linear-gradient(to right, var(--line) 1px, transparent 1px);
    background-size: calc(100% / var(--days)) 100%;
  }
  .scroll {
    overflow-y: auto;
    min-height: 0;
  }
  .body {
    display: grid;
    grid-template-columns: var(--gutter) 1fr;
    position: relative;
  }
  .hours {
    position: relative;
  }
  .hour {
    position: absolute;
    right: var(--space-3);
    transform: translateY(-50%);
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .columns {
    display: grid;
    grid-template-columns: repeat(var(--days), 1fr);
  }
  .column {
    position: relative;
    /* WebKit stretched the first column holding a timed event to the width
       of the whole grid on the first layout (an explicit width resolves
       against the grid area, so it cannot). */
    width: 100%;
    border-left: 1px solid var(--line);
  }
  .off {
    position: absolute;
    left: 0;
    right: 0;
    background: var(--off-hours);
    pointer-events: none;
  }
  .line {
    position: absolute;
    left: 0;
    right: 0;
    border-top: 1px solid var(--line);
    pointer-events: none;
  }
  .event {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0;
    text-align: left;
    min-width: 0;
    overflow: hidden;
    padding: var(--space-1) var(--space-3);
    background: var(--c-soft);
    color: var(--c-text);
    border: 0;
    border-left: 3px solid var(--c);
    border-radius: calc(var(--radius-sm) + 1px);
    box-shadow: none;
    font-size: var(--text-sm);
    line-height: 1.3;
    height: auto;
    cursor: default;
  }
  .event:hover:not(:disabled) {
    background: var(--c-soft);
    filter: brightness(0.97);
  }
  .event.free {
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--c);
  }
  .acct {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .acct-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--acct);
  }
  .lock {
    font-size: 10px;
    margin-right: 3px;
  }
  .event.tentative {
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 6px,
      color-mix(in srgb, var(--c) 22%, transparent) 6px 8px
    );
  }
  .event.cancelled .title {
    text-decoration: line-through;
  }
  .event.pending {
    border-left-style: dashed;
  }
  .event.selected {
    outline: 2px solid var(--c);
    outline-offset: 0;
    box-shadow: var(--shadow-2);
    z-index: 2;
  }
  .event .title {
    font-weight: var(--weight-strong);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
  }
  .event .meta {
    font-size: var(--text-xs);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
  }
  .timed {
    position: absolute;
    z-index: 1;
    touch-action: none;
  }
  .timed.dragging {
    opacity: 0.85;
    z-index: 3;
    box-shadow: var(--shadow-2);
  }
  .allday-event {
    margin: 2px;
    justify-content: center;
    min-height: 22px;
  }
  .now {
    position: absolute;
    left: -4px;
    right: 0;
    height: 2px;
    background: var(--danger);
    z-index: 4;
    pointer-events: none;
  }
  .now::before {
    content: "";
    position: absolute;
    left: 0;
    top: -3px;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--danger);
  }
</style>
