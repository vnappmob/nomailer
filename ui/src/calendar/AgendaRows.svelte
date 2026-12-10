<script lang="ts">
  import type { Occurrence } from "../bridge";
  import { clock, meetingLink, rowLabel, type AgendaDay, type AgendaRow } from "./myDay";

  /**
   * One day's events as agenda rows, shared by the calendar peek and the My
   * Day pane (card ux-118, design system "Calendar peek and My Day"): time,
   * the calendar's colour bar (striped when tentative), title and location,
   * Now for an event in progress, Join for a meeting link, and the now line.
   * Read-only: a row opens the event; nothing here writes.
   */
  let {
    day,
    now,
    styleOf,
    stop = null,
    join = false,
    nothingElse = "Nothing else today.",
    onopen,
    ondblopen,
    onjoin,
  }: {
    day: AgendaDay<Occurrence>;
    now: number;
    styleOf: (o: Occurrence) => string;
    /** The key of the row that is the tab stop (`eventId/recurrenceId`), or null for none. */
    stop?: string | null;
    /** Offer Join for an event whose location holds an `https:` address. */
    join?: boolean;
    nothingElse?: string;
    onopen: (o: Occurrence, el: HTMLElement) => void;
    ondblopen?: (o: Occurrence) => void;
    onjoin?: (url: string) => void;
  } = $props();

  const keyOf = (r: AgendaRow<Occurrence>) => `${r.o.eventId}/${r.o.recurrenceId ?? ""}`;
</script>

{#snippet nowLine()}
  <div class="nowl" aria-hidden="true"><span>{clock(now)}</span></div>
{/snippet}

{#each day.rows as r, i (keyOf(r) + (r.allDay ? "/a" : ""))}
  {#if i === day.nowAt && !day.nothingElse}{@render nowLine()}{/if}
  {@const link = join && !r.now && !r.past ? meetingLink(r.o.location) : null}
  <div class="ev" class:past={r.past} class:tent={r.tentative} style={styleOf(r.o)}>
    <button
      class="main"
      data-agenda-row={keyOf(r)}
      tabindex={stop === keyOf(r) ? 0 : -1}
      aria-label={rowLabel(r)}
      onclick={(e) => onopen(r.o, e.currentTarget)}
      ondblclick={() => ondblopen?.(r.o)}
    >
      <time>{r.time}</time><i aria-hidden="true"></i><span class="tx"
        ><b>{r.o.title || "(No title)"}</b>{#if r.o.location}<small>{r.o.location}</small>{/if}</span
      >
    </button>
    {#if r.now}
      <span class="nowp" aria-hidden="true">Now</span>
    {:else if link}
      <button class="join" onclick={() => onjoin?.(link)}>Join</button>
    {/if}
  </div>
{/each}
{#if day.nowAt === day.rows.length && !day.nothingElse}{@render nowLine()}{/if}
{#if day.nothingElse}<p class="empty">{nothingElse}</p>{/if}

<style>
  .ev {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-2);
    border-radius: var(--radius-sm);
  }
  .ev:hover {
    background: var(--surface-hover);
  }
  .main {
    display: grid;
    grid-template-columns: var(--agenda-time, 44px) 3px minmax(0, 1fr);
    gap: 0 var(--space-3);
    align-items: center;
    min-height: 36px;
    width: 100%;
    padding: 3px var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: inherit;
    text-align: left;
    font: inherit;
    font-size: var(--text-sm);
    font-weight: normal;
  }
  .main:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  time {
    align-self: start;
    padding-top: 2px;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  i {
    align-self: stretch;
    margin: 2px 0;
    border-radius: 2px;
    background: var(--c);
  }
  .tent i {
    background: repeating-linear-gradient(45deg, var(--c) 0 2px, transparent 2px 4px);
    box-shadow: inset 0 0 0 1px var(--c);
  }
  .tx {
    min-width: 0;
  }
  b {
    display: block;
    overflow: hidden;
    color: var(--text);
    font-weight: 600;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  small {
    display: block;
    overflow: hidden;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .past b {
    color: var(--text-tertiary);
    font-weight: 500;
  }
  .past time {
    color: var(--text-tertiary);
  }
  .nowp {
    margin-right: var(--space-3);
    padding: 0 6px;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 11px;
    font-weight: 600;
    line-height: 18px;
  }
  .join {
    min-height: 24px;
    margin-right: var(--space-2);
    padding: 0 10px;
    font-size: var(--text-xs);
  }
  .nowl {
    position: relative;
    height: 0;
    margin: 4px var(--space-3) 4px calc(var(--agenda-time, 44px) + var(--space-3));
    border-top: 1.5px solid var(--danger);
  }
  .nowl span {
    position: absolute;
    top: -8px;
    left: calc(-1 * var(--agenda-time, 44px));
    color: var(--danger);
    font-size: 11px;
    font-weight: 650;
    font-variant-numeric: tabular-nums;
  }
  .empty {
    margin: 0;
    padding: 6px var(--space-3) 10px;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
</style>
