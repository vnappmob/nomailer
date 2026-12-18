<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { getBridge, type CoreBridge, type Reminder, type ReminderRef } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { visiblePoll } from "../lib/visiblePoll";
  import { DEFAULT_SNOOZE, SNOOZE_CHOICES, dueIn, select, snoozeUntil } from "./logic";

  /**
   * The Reminders window (P3): the event alerts that are due, with Dismiss,
   * Dismiss all, Open item and Snooze. It reads the local store through the
   * bridge and keeps no reminder state of its own. See "Reminders" in
   * docs/06-design-system.md.
   */
  /**
   * `embedded` is the web client's panel: the list sits inside the page, so
   * its keys are handled only while it has the focus and it is as tall as
   * its content. `onempty` is called when nothing is due any more.
   */
  let { embedded = false, onempty }: { embedded?: boolean; onempty?: () => void } = $props();
  let bridge = $state<CoreBridge | null>(null);
  let list = $state<Reminder[]>([]);
  let loaded = $state(false);
  let selected = $state<Set<number>>(new Set());
  let anchor = $state<number | null>(null);
  let snooze = $state(DEFAULT_SNOOZE);
  let now = $state(Date.now());
  let error = $state<string | null>(null);

  const keyOf = (r: Reminder) => `${r.accountId}/${r.emailId ?? ""}/${r.eventId}/${r.recurrenceId ?? ""}/${r.alert}/${r.fireAt}`;
  const refOf = (r: Reminder): ReminderRef => ({
    eventId: r.eventId,
    recurrenceId: r.recurrenceId,
    alert: r.alert,
    fireAt: r.fireAt,
    ...(r.emailId !== undefined ? { emailId: r.emailId } : {}),
  });
  const chosen = $derived(list.filter((_, i) => selected.has(i)));

  async function load() {
    if (!bridge) return;
    try {
      const keep = new Set(chosen.map(keyOf));
      list = await bridge.calendar.reminders.list();
      // The selection follows the reminders, not their positions.
      selected = new Set(list.flatMap((r, i) => (keep.has(keyOf(r)) ? [i] : [])));
      if (selected.size === 0 && list.length > 0) selected = new Set([0]);
      loaded = true;
      error = null;
      if (list.length === 0) onempty?.();
    } catch (e) {
      error = String(e);
    }
  }

  async function act(work: () => Promise<void>) {
    try {
      await work();
    } catch (e) {
      error = String(e);
    }
    await load();
  }

  const dismiss = () => act(() => bridge!.calendar.reminders.dismiss(chosen.map(refOf)));
  const dismissAll = () => act(() => bridge!.calendar.reminders.dismiss(list.map(refOf)));
  const snoozeSelected = () => {
    const choice = SNOOZE_CHOICES.find((c) => c.id === snooze) ?? SNOOZE_CHOICES[0];
    if (!choice) return;
    const t = Date.now();
    return act(() =>
      bridge!.calendar.reminders.snooze(chosen.map((r) => ({ ...refOf(r), until: snoozeUntil(choice, t, r.start) }))),
    );
  };
  const openItem = () => {
    const first = chosen[0];
    if (first) void act(() => bridge!.calendar.reminders.openItem(refOf(first)));
  };

  function click(e: MouseEvent, index: number) {
    const next = select(selected, index, anchor, { shift: e.shiftKey, toggle: e.metaKey || e.ctrlKey });
    selected = next.selected;
    anchor = next.anchor;
  }

  function keydown(e: KeyboardEvent) {
    const target = e.target;
    if (target instanceof HTMLElement && ["SELECT", "BUTTON"].includes(target.tagName)) return;
    const last = anchor ?? 0;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const i = Math.min(list.length - 1, Math.max(0, last + (e.key === "ArrowDown" ? 1 : -1)));
      selected = new Set([i]);
      anchor = i;
    } else if (e.key === "Enter" && chosen.length) {
      e.preventDefault();
      openItem();
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      void dismiss();
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      selected = new Set(list.map((_, i) => i));
    }
  }

  function when(r: Reminder): string {
    // A follow-up of a flagged message (card p4-23): its sender and due date.
    if (r.kind === "followUp") {
      const due = r.due ? new Date(`${r.due}T12:00:00`).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" }) : null;
      return [r.sender, due ? `Due ${due}` : "Follow up"].filter(Boolean).join(" · ");
    }
    const s = new Date(r.start);
    const day = s.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
    const text = r.allDay ? `${day} · all day` : `${day}, ${s.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
    return [text, r.location ?? r.calendar].filter(Boolean).join(" · ");
  }

  let stop: (() => void) | undefined;
  let stopTick: (() => void) | undefined;
  onMount(async () => {
    try {
      bridge = await getBridge();
      stop = await bridge.calendar.reminders.onChanged(() => void load());
      await load();
    } catch (e) {
      error = String(e);
    }
    // The "Due in" column counts down; the list is read again in case an event moved.
    // Only while the window shows (card perf-09).
    stopTick = visiblePoll(
      () => {
        now = Date.now();
        void load();
      },
      15_000,
      document,
    );
  });
  onDestroy(() => {
    stop?.();
    stopTick?.();
  });
</script>

<svelte:window onkeydown={(e) => !embedded && keydown(e)} />

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<main class="reminders" class:embedded tabindex={embedded ? 0 : undefined} onkeydown={embedded ? keydown : undefined}>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="table" role="listbox" aria-label="Reminders" aria-multiselectable="true">
    <div class="head" aria-hidden="true"><span>Subject</span><span>Due in</span></div>
    {#each list as r, i (keyOf(r))}
      {@const due = dueIn(now, r.start)}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div
        class="row"
        class:selected={selected.has(i)}
        role="option"
        aria-selected={selected.has(i)}
        tabindex="-1"
        onclick={(e) => click(e, i)}
        ondblclick={openItem}
      >
        <span class="icon" class:flag={r.kind === "followUp"}><Icon name={r.kind === "followUp" ? "flag" : "calendar"} size={16} /></span>
        <span class="what"
          ><span class="title">{r.title || (r.kind === "followUp" ? "(no subject)" : "(No title)")}</span><span class="sub">{when(r)}</span></span
        >
        <span class="due" class:overdue={due.overdue}>{due.text}</span>
      </div>
    {:else}
      {#if loaded}
        <div class="empty" role="status">
          <Icon name="bell" size={32} />
          <p class="empty-title">No reminders are due</p>
          <p>Reminders for your events and flagged messages show up here when they're due.</p>
        </div>
      {/if}
    {/each}
  </div>
  <footer>
    <div class="buttons">
      <button disabled={list.length === 0} onclick={dismissAll}>Dismiss all</button>
      <span class="spacer"></span>
      <button disabled={chosen.length !== 1} onclick={openItem}>Open item</button>
      <button class="primary" disabled={chosen.length === 0} onclick={dismiss}>Dismiss</button>
    </div>
    <div class="snooze">
      <label for="snooze">Snooze until</label>
      <select id="snooze" bind:value={snooze}>
        {#each SNOOZE_CHOICES as c (c.id)}<option value={c.id}>{c.label}</option>{/each}
      </select>
      <button disabled={chosen.length === 0} onclick={snoozeSelected}>Snooze</button>
    </div>
  </footer>
</main>

<style>
  .reminders {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    height: 100vh;
    background: var(--surface);
    color: var(--text);
    font-size: var(--text-md);
  }
  .reminders.embedded {
    height: auto;
    max-height: min(420px, 60vh);
    outline: none;
  }
  .error {
    margin: 0;
    padding: var(--space-3) var(--space-5);
    color: var(--danger);
  }
  .table {
    grid-row: 2;
    overflow: auto;
    min-height: 0;
  }
  .head,
  .row {
    display: grid;
    grid-template-columns: 24px minmax(0, 1fr) 140px;
    align-items: center;
    column-gap: var(--space-3);
    padding: 0 var(--space-5);
  }
  .head {
    position: sticky;
    top: 0;
    grid-template-columns: minmax(0, 1fr) 140px;
    padding-left: calc(var(--space-5) + 24px + var(--space-3));
    height: 32px;
    background: var(--surface);
    border-bottom: 1px solid var(--line);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-tertiary);
  }
  .row {
    min-height: 52px;
    padding-block: var(--space-2);
    border-bottom: 1px solid var(--line);
    cursor: default;
    user-select: none;
  }
  .row.selected {
    background: var(--surface-selected);
  }
  .icon {
    color: var(--accent);
    display: grid;
    place-items: center;
  }
  .icon.flag {
    color: var(--flag);
  }
  .what {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .title {
    font-weight: var(--weight-strong);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    font-size: var(--text-sm);
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .due {
    color: var(--text-secondary);
  }
  .due.overdue {
    color: var(--danger);
    font-weight: var(--weight-medium);
  }
  /* The reading pane's quiet empty state, centred in the list (F27). */
  .empty {
    display: grid;
    justify-items: center;
    align-content: center;
    gap: var(--space-2);
    height: 100%;
    padding: var(--space-6) var(--space-5);
    text-align: center;
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  .empty p {
    margin: 0;
    max-width: 18rem;
  }
  .empty .empty-title {
    margin-top: var(--space-3);
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  footer {
    grid-row: 3;
    padding: var(--space-4) var(--space-5);
    border-top: 1px solid var(--line);
    background: var(--pane-folders);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .buttons,
  .snooze {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .spacer {
    flex: 1;
  }
  .snooze label {
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .snooze select {
    flex: 1;
    min-width: 0;
  }
</style>
