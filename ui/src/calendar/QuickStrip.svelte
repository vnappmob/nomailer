<script lang="ts">
  /**
   * The strip under a block made by dragging on the calendar (card ux-114):
   * the calendar to save to, More options, and the keys. The parent places it
   * and owns the title field; clicks inside it do not count as "elsewhere".
   */
  let {
    calendars,
    calendarId = $bindable(),
    style = "",
    onmore,
    onkeydown,
  }: {
    calendars: { id: number; name: string; group: string | null }[];
    calendarId: number;
    /** Position, as inline style. */
    style?: string;
    onmore: () => void;
    onkeydown: (e: KeyboardEvent) => void;
  } = $props();
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="strip" data-quick {style} {onkeydown}>
  <select aria-label="Calendar" bind:value={calendarId}>
    {#each [...new Set(calendars.map((c) => c.group))] as group (group)}
      {#if group}
        <optgroup label={group}>
          {#each calendars.filter((c) => c.group === group) as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
        </optgroup>
      {:else}
        {#each calendars.filter((c) => c.group === null) as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
      {/if}
    {/each}
  </select>
  <button type="button" class="more" onclick={onmore}>More options</button>
  <span class="keys"><kbd>Enter</kbd> Save <kbd>Esc</kbd> Cancel</span>
</div>

<style>
  .strip {
    position: absolute;
    z-index: 11;
    box-sizing: border-box;
    width: 316px;
    max-width: 100%;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3) var(--space-5);
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    box-shadow: var(--shadow-2);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .strip select {
    min-width: 0;
    max-width: 180px;
  }
  .more {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent);
    font-weight: var(--weight-strong);
    min-height: 0;
  }
  .keys {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
  kbd {
    font: inherit;
    padding: 0 var(--space-2);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
  }
</style>
