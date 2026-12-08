<script lang="ts">
  import type { Occurrence } from "../bridge";
  import { isAllDayLike, onDay, rowWeek, sameDay } from "./dates";

  /**
   * The month view: whole weeks, each day listing its events (all-day ones
   * first). The day number opens the day; a double-click on a day creates an
   * event on it.
   */
  let {
    days,
    month,
    occurrences,
    now,
    selectedKey,
    keyOf,
    styleOf,
    weekNumbers = false,
    onselect,
    onopen,
    onmenu,
    onday,
    oncreate,
  }: {
    days: Date[];
    month: number;
    occurrences: Occurrence[];
    now: number;
    selectedKey: string | null;
    keyOf: (o: Occurrence) => string;
    /** The custom properties (`--c`, `--c-soft`, `--c-text`) of the event's calendar. */
    styleOf: (o: Occurrence) => string;
    /** A column with the ISO week number of each row. */
    weekNumbers?: boolean;
    onselect: (o: Occurrence, anchor: HTMLElement) => void;
    onopen: (o: Occurrence) => void;
    /** Opens the event's context menu at a point (card ux-112). */
    onmenu?: (o: Occurrence, x: number, y: number) => void;
    onday: (day: Date) => void;
    oncreate: (day: Date) => void;
  } = $props();

  function menuAt(e: MouseEvent | KeyboardEvent, o: Occurrence) {
    if (!onmenu) return;
    e.preventDefault();
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    if (e instanceof MouseEvent) onmenu(o, e.clientX, e.clientY);
    else onmenu(o, box.left, box.bottom);
  }

  const MAX = 3;
  const head = $derived(days.slice(0, 7).map((d) => d.toLocaleDateString(undefined, { weekday: "short" })));
  const perDay = $derived(
    days.map((d) =>
      occurrences
        .filter((o) => onDay(o, d))
        .sort((a, b) => Number(isAllDayLike(b)) - Number(isAllDayLike(a)) || a.start - b.start),
    ),
  );

  function time(t: number): string {
    return new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

</script>

<div class="month" class:numbered={weekNumbers} style:--weeks={days.length / 7}>
  {#if weekNumbers}<span class="dow wk" title="Week number">Wk</span>{/if}
  {#each head as h (h)}<span class="dow">{h}</span>{/each}
  {#each days as day, i (day.getTime())}
    {@const list = perDay[i] ?? []}
    {#if weekNumbers && i % 7 === 0}
      {@const w = rowWeek(days.slice(i, i + 7))}
      <span class="weekno" title="Week {w.week}, {w.year}">{w.week}</span>
    {/if}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="cell"
      class:other={day.getMonth() !== month}
      class:weekend={day.getDay() === 0 || day.getDay() === 6}
      ondblclick={(e) => e.target === e.currentTarget && oncreate(day)}
    >
      <button class="num" class:today={sameDay(day, new Date(now))} onclick={() => onday(day)} aria-label="Open {day.toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long' })}"
        >{day.getDate()}</button
      >
      {#each list.slice(0, MAX) as o (keyOf(o))}
        {@const whole = isAllDayLike(o)}
        <button
          class="event"
          class:whole
          class:selected={selectedKey === keyOf(o)}
          class:tentative={o.myStatus === "tentative" || o.showAs === "tentative"}
          class:free={o.showAs === "free"}
          style={styleOf(o)}
          title={o.title}
          onclick={(e) => onselect(o, e.currentTarget)}
          oncontextmenu={(e) => menuAt(e, o)}
          onkeydown={(e) => (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) && menuAt(e, o)}
          ondblclick={() => onopen(o)}
          >{#if !whole}<span class="time">{time(o.start)}</span>{/if}<span class="title">{#if o.private}<span class="lock" aria-label="Private" title="Private">🔒︎</span>{/if}{o.title || "(No title)"}</span></button
        >
      {/each}
      {#if list.length > MAX}
        <button class="more link" onclick={() => onday(day)}>{list.length - MAX} more</button>
      {/if}
    </div>
  {/each}
</div>

<style>
  .month {
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    grid-template-rows: auto repeat(var(--weeks), minmax(0, 1fr));
    height: 100%;
    min-height: 0;
    background: var(--surface);
  }
  .month.numbered {
    grid-template-columns: 36px repeat(7, minmax(0, 1fr));
  }
  .dow.wk,
  .weekno {
    padding-inline: var(--space-2);
    text-align: center;
    color: var(--text-tertiary);
  }
  .weekno {
    padding-top: var(--space-3);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    border-right: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
    background: var(--pane-folders);
  }
  .dow {
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-sm);
    color: var(--text-secondary);
    border-bottom: 1px solid var(--line);
  }
  .cell {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
    overflow: hidden;
    padding: var(--space-2);
    border-right: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
  }
  .cell.weekend {
    background: var(--off-hours);
  }
  .num {
    align-self: flex-start;
    min-width: 24px;
    height: 22px;
    padding: 0 var(--space-2);
    border: 0;
    background: transparent;
    box-shadow: none;
    border-radius: var(--radius-full);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--text);
  }
  .other .num {
    color: var(--text-tertiary);
  }
  .num.today {
    background: var(--accent);
    color: var(--accent-text);
  }
  .event {
    display: flex;
    flex: none;
    justify-content: flex-start;
    gap: var(--space-2);
    align-items: baseline;
    min-width: 0;
    height: 20px;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: none;
    color: var(--text);
    font-size: var(--text-xs);
    text-align: left;
  }
  .event::before {
    content: "";
    flex: none;
    align-self: center;
    width: 6px;
    height: 6px;
    border-radius: var(--radius-full);
    background: var(--c);
  }
  .event.whole {
    background: var(--c-soft);
    color: var(--c-text);
    border-left: 3px solid var(--c);
  }
  .event.whole::before {
    display: none;
  }
  .event.free {
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--c);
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
  .event.selected {
    outline: 2px solid var(--c);
  }
  .time {
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
  }
  .title {
    font-weight: var(--weight-medium);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .more {
    align-self: flex-start;
    font-size: var(--text-xs);
    padding: 0 var(--space-2);
  }
</style>
