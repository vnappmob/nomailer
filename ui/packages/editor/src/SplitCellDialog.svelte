<script lang="ts">
  /**
   * Split cell (card ux-97, D96; screen `cmpx-table-split`): the number of
   * columns and rows, 1 to 10 each. The text stays in the first new cell.
   */
  import { onMount } from "svelte";
  import { MAX_SPLIT } from "./tableGrid.ts";

  let {
    cols,
    rows,
    onsave,
    oncancel,
  }: {
    cols: number;
    rows: number;
    onsave: (cols: number, rows: number) => void;
    oncancel: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let c = $state(cols);
  // svelte-ignore state_referenced_locally
  let r = $state(rows);
  let first: HTMLInputElement | undefined = $state();

  onMount(() => {
    first?.focus();
    first?.select();
  });

  const clamp = (n: number) => Math.max(1, Math.min(MAX_SPLIT, Math.round(Number.isFinite(n) ? n : 1)));

  function submit(event: Event) {
    event.preventDefault();
    onsave(clamp(c), clamp(r));
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="backdrop"
  role="dialog"
  aria-modal="true"
  aria-label="Split cell"
  tabindex="-1"
  onkeydown={(e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }}
>
  <form class="dialog dlg-s" onsubmit={submit}>
    <h2>Split cell</h2>
    <div class="grid">
      <label for="nm-split-cols">Number of columns</label>
      <input id="nm-split-cols" bind:this={first} type="number" min="1" max={MAX_SPLIT} step="1" bind:value={c} />
      <label for="nm-split-rows">Number of rows</label>
      <input id="nm-split-rows" type="number" min="1" max={MAX_SPLIT} step="1" bind:value={r} />
    </div>
    <p class="hint">The text stays in the first new cell.</p>
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit">OK</button>
    </div>
  </form>
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: 1fr 92px;
    gap: var(--space-3) var(--space-4);
    align-items: center;
    margin: var(--space-4) 0;
  }
  .grid label {
    color: var(--text-secondary);
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
  }
</style>
