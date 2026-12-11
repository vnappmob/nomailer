<script lang="ts">
  import { tick, type Snippet } from "svelte";
  import Icon from "../lib/Icon.svelte";
  import { addDays, addMonths, currentWeekStart, monthWeeks, rowWeek, sameDay, weekdayOrder, type WeekStart } from "./dates";

  /** The month navigator in the calendar pane: picks a day, highlights the days shown. */
  let {
    month,
    shown,
    today,
    onpick,
    onmonth,
    weekNumbers = false,
    picked = null,
    label,
    weekStart = currentWeekStart(),
    lead,
  }: {
    month: Date;
    /** The days the view shows. */
    shown: Date[];
    today: Date;
    onpick: (day: Date) => void;
    onmonth: (month: Date) => void;
    /** A column with the ISO week number of each row. */
    weekNumbers?: boolean;
    /**
     * The chosen day of a date field's popover (ux-08): marked pressed, and
     * the tab stop before today.
     */
    picked?: Date | null;
    /** The grid's name; the month and year by default. */
    label?: string;
    /** The first day of the week (card p4-22); the calendar preference by default. */
    weekStart?: WeekStart;
    /** A control before the title in the header row (My Day's twisty, card ux-125). */
    lead?: Snippet;
  } = $props();

  const weeks = $derived(monthWeeks(month, weekStart));
  const title = $derived(month.toLocaleDateString(undefined, { month: "long", year: "numeric" }));
  const NAMES = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
  const HEAD = $derived(weekdayOrder(weekStart).map((d) => NAMES[d] ?? ""));
  const isShown = (d: Date) => shown.some((s) => sameDay(s, d));

  // Keyboard (ux-03): the month is one tab stop, the day last moved to, else
  // today, else the first shown day, else the 1st; the arrow keys move by a
  // day or a week and turn the month at its edges, Home and End go to the
  // start and end of the week, Enter or Space picks the day.
  let cursor = $state<Date | null>(null);
  const days = $derived(weeks.flat());
  const stop = $derived.by(() => {
    const inGrid = (d: Date | null | undefined) => (d && days.some((x) => sameDay(x, d)) ? d : null);
    return (
      inGrid(cursor) ??
      inGrid(picked) ??
      inGrid(today) ??
      inGrid(shown[0]) ??
      new Date(month.getFullYear(), month.getMonth(), 1)
    );
  });
  const dayKey = (d: Date) => `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;

  async function dayKeydown(e: KeyboardEvent, day: Date) {
    const index = (day.getDay() - weekStart + 7) % 7;
    const step: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7, Home: -index, End: 6 - index };
    if ((e.key === "Enter" || e.key === " ") && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) {
      // Picked here rather than by the button's own activation: Firefox
      // activates a button on the key press after the focus has already
      // moved to the date field, so the Enter reached the field's form too.
      e.preventDefault();
      e.stopPropagation();
      cursor = day;
      onpick(day);
      return;
    }
    const delta = step[e.key];
    if (delta === undefined || e.metaKey || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    // The arrow keys also open the next or previous message; here they only move between days.
    e.stopPropagation();
    const next = addDays(day, delta);
    cursor = next;
    if (!days.some((d) => sameDay(d, next))) onmonth(new Date(next.getFullYear(), next.getMonth(), 1));
    await tick();
    table?.querySelector<HTMLButtonElement>(`[data-day="${dayKey(next)}"]`)?.focus();
  }
  let table = $state<HTMLTableElement | null>(null);

  /** Moves the focus to the month's tab stop. */
  export function focus() {
    table?.querySelector<HTMLButtonElement>('button.day[tabindex="0"]')?.focus();
  }
</script>

<div class="mini">
  <div class="head">
    {@render lead?.()}
    <span class="title">{title}</span>
    <button class="quiet icon-only" aria-label="Previous month" onclick={() => onmonth(addMonths(month, -1))}
      ><span class="flip"><Icon name="chevronRight" size={14} /></span></button
    >
    <button class="quiet icon-only" aria-label="Next month" onclick={() => onmonth(addMonths(month, 1))}
      ><Icon name="chevronRight" size={14} /></button
    >
  </div>
  <table aria-label={label ? `${label}, ${title}` : title} bind:this={table}>
    <thead>
      <tr>
        {#if weekNumbers}<th scope="col" class="wk" title="Week number">Wk</th>{/if}
        {#each HEAD as h (h)}<th scope="col">{h}</th>{/each}
      </tr>
    </thead>
    <tbody>
      {#each weeks as week, w (w)}
        <tr>
          {#if weekNumbers && week[0]}
            {@const w = rowWeek(week)}
            <th scope="row" class="wk" title="Week {w.week}, {w.year}">{w.week}</th>
          {/if}
          {#each week as day (day.getTime())}
            <td>
              <button
                class="day"
                class:other={day.getMonth() !== month.getMonth()}
                class:shown={isShown(day)}
                class:today={sameDay(day, today)}
                aria-current={sameDay(day, today) ? "date" : undefined}
                aria-pressed={picked ? sameDay(day, picked) : undefined}
                data-day={dayKey(day)}
                tabindex={sameDay(day, stop) ? 0 : -1}
                onkeydown={(e) => void dayKeydown(e, day)}
                aria-label={day.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}
                onclick={() => {
                  cursor = day;
                  onpick(day);
                }}>{day.getDate()}</button
              >
            </td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .mini {
    padding: var(--space-4) var(--space-4) var(--space-3);
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    margin-bottom: var(--space-3);
  }
  .title {
    flex: 1;
    font-weight: var(--weight-strong);
    font-size: var(--text-md);
  }
  .head button {
    width: var(--control-h-sm);
    height: var(--control-h-sm);
    padding: 0;
    display: grid;
    place-items: center;
  }
  .flip {
    display: inline-flex;
    transform: scaleX(-1);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    table-layout: fixed;
  }
  th {
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    color: var(--text-tertiary);
    padding-bottom: var(--space-2);
  }
  th.wk {
    width: 22px;
    font-size: var(--text-xs);
    font-weight: var(--weight-regular, 400);
    font-variant-numeric: tabular-nums;
    color: var(--text-tertiary);
  }
  td {
    padding: 1px 0;
    text-align: center;
  }
  .day {
    width: 26px;
    height: 26px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-full);
    background: transparent;
    box-shadow: none;
    font-size: var(--text-sm);
    color: var(--text);
  }
  .day.other {
    color: var(--text-tertiary);
  }
  .day.shown {
    background: var(--surface-selected);
  }
  .day.today {
    background: var(--accent);
    color: var(--accent-text);
    font-weight: var(--weight-strong);
  }
</style>
