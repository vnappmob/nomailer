<script lang="ts">
  /**
   * Table properties (card ux-97, D96; screen `cmpx-table-properties`), two
   * tabs. Table: width (Automatic or a number of pixels), alignment, borders
   * and their colour. Column and cell: the current column's width, vertical
   * alignment of the selected cells, cell padding and the header row. OK
   * applies everything as one step of Undo.
   */
  import { onMount } from "svelte";
  import { DEFAULT_BORDER_COLOUR, SHADING_COLOURS } from "./tableGrid.ts";
  import type { TableSettings } from "./tables.ts";

  let {
    settings,
    maxWidth,
    onsave,
    oncancel,
  }: {
    settings: TableSettings;
    /** The widest the table may be: the editor's text width. */
    maxWidth: number;
    onsave: (s: TableSettings) => void;
    oncancel: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let s = $state<TableSettings>({ ...settings });
  // svelte-ignore state_referenced_locally
  let fixed = $state(settings.width !== null);
  // svelte-ignore state_referenced_locally
  let width = $state(settings.width ?? Math.min(maxWidth, 470));
  let tab = $state<"table" | "cell">("table");
  let firstTab: HTMLButtonElement | undefined = $state();

  onMount(() => firstTab?.focus());

  const clamp = (n: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, Math.round(Number.isFinite(n) ? n : lo)));

  function submit(event: Event) {
    event.preventDefault();
    onsave({
      ...s,
      width: fixed ? clamp(width, 48, maxWidth) : null,
      columnWidth: clamp(s.columnWidth, 24, maxWidth),
    });
  }

  function tabKeys(e: KeyboardEvent) {
    if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
      e.preventDefault();
      tab = tab === "table" ? "cell" : "table";
      (document.getElementById(`nm-tp-tab-${tab}`) as HTMLButtonElement | null)?.focus();
    }
  }

  const colourName = (v: string | null) => SHADING_COLOURS.find((c) => c.value === (v ?? DEFAULT_BORDER_COLOUR))?.name ?? "Grey";
</script>

{#snippet seg<T extends string>(label: string, options: ReadonlyArray<[T, string]>, value: T, set: (v: T) => void)}
  <div class="seg" role="radiogroup" aria-label={label}>
    {#each options as [v, text] (v)}
      <button type="button" role="radio" aria-checked={value === v} class:on={value === v} onclick={() => set(v)}>{text}</button>
    {/each}
  </div>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="backdrop"
  role="dialog"
  aria-modal="true"
  aria-label="Table properties"
  tabindex="-1"
  onkeydown={(e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }}
>
  <form class="dialog dlg-m" onsubmit={submit}>
    <h2>Table properties</h2>
    <div class="tabs" role="tablist" aria-label="Table properties">
      <button
        bind:this={firstTab}
        id="nm-tp-tab-table"
        type="button"
        role="tab"
        aria-selected={tab === "table"}
        aria-controls="nm-tp-panel"
        tabindex={tab === "table" ? 0 : -1}
        class:on={tab === "table"}
        onclick={() => (tab = "table")}
        onkeydown={tabKeys}>Table</button
      >
      <button
        id="nm-tp-tab-cell"
        type="button"
        role="tab"
        aria-selected={tab === "cell"}
        aria-controls="nm-tp-panel"
        tabindex={tab === "cell" ? 0 : -1}
        class:on={tab === "cell"}
        onclick={() => (tab = "cell")}
        onkeydown={tabKeys}>Column and cell</button
      >
    </div>
    <div id="nm-tp-panel" class="grid" role="tabpanel" aria-labelledby="nm-tp-tab-{tab}">
      {#if tab === "table"}
        <span>Width</span>
        <span class="row">
          {@render seg("Width", [["auto", "Automatic"], ["fixed", "Fixed"]] as const, fixed ? "fixed" : "auto", (v) => (fixed = v === "fixed"))}
          <label class="num"><input type="number" aria-label="Table width in pixels" min="48" max={maxWidth} step="1" bind:value={width} disabled={!fixed} />px</label>
        </span>
        <span>Alignment</span>
        {@render seg("Alignment", [["left", "Left"], ["center", "Center"]] as const, s.align, (v) => (s.align = v))}
        <span>Borders</span>
        <span class="row">
          {@render seg("Borders", [["all", "All"], ["outside", "Outside"], ["none", "None"]] as const, s.borders, (v) => (s.borders = v))}
          <span class="swatch" style:background={s.borderColour ?? DEFAULT_BORDER_COLOUR} aria-hidden="true"></span>
          <select aria-label="Border colour" value={s.borderColour ?? DEFAULT_BORDER_COLOUR} disabled={s.borders === "none"} onchange={(e) => (s.borderColour = e.currentTarget.value === DEFAULT_BORDER_COLOUR ? null : e.currentTarget.value)}>
            {#each SHADING_COLOURS as c (c.value)}
              <option value={c.value}>{c.name}</option>
            {/each}
          </select>
        </span>
        <span>Preview</span>
        <span
          class="preview"
          class:outside={s.borders !== "none"}
          class:inner={s.borders === "all"}
          class:centered={s.align === "center"}
          style:--pv={s.borderColour ?? DEFAULT_BORDER_COLOUR}
          aria-label="{s.borders === 'none' ? 'No borders' : s.borders === 'outside' ? 'Outside border' : 'All borders'}, {colourName(s.borderColour)}"
          role="img"
          ><i></i><i></i><i></i><i></i><i></i><i></i></span
        >
      {:else}
        <span>Column width</span>
        <label class="num"><input type="number" aria-label="Column width in pixels" min="24" max={maxWidth} step="1" bind:value={s.columnWidth} />px</label>
        <span>Vertical alignment</span>
        {@render seg("Vertical alignment", [["top", "Top"], ["middle", "Middle"], ["bottom", "Bottom"]] as const, s.verticalAlign, (v) => (s.verticalAlign = v))}
        <span>Cell padding</span>
        {@render seg("Cell padding", [["compact", "Compact"], ["normal", "Normal"], ["wide", "Wide"]] as const, s.padding, (v) => (s.padding = v))}
        <span>Header row</span>
        <label class="check"><input type="checkbox" bind:checked={s.headerRow} />Repeat the first row's style (bold, shaded)</label>
      {/if}
    </div>
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit">OK</button>
    </div>
  </form>
</div>

<style>
  .tabs {
    display: flex;
    gap: 2px;
    border-bottom: 1px solid var(--line);
    margin: var(--space-3) 0 0;
  }
  .tabs button {
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    background: none;
    box-shadow: none;
    margin-bottom: -1px;
    padding: var(--space-3) var(--space-4);
    color: var(--text-secondary);
  }
  .tabs button.on {
    color: var(--text);
    font-weight: 600;
    border-bottom-color: var(--accent);
  }
  .grid {
    display: grid;
    grid-template-columns: 130px 1fr;
    gap: var(--space-4) var(--space-4);
    align-items: center;
    margin: var(--space-5) 0;
    min-height: 168px;
    align-content: start;
  }
  .grid > span:nth-child(odd) {
    color: var(--text-secondary);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .seg {
    justify-self: start;
    display: inline-flex;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }
  .seg button {
    min-height: 28px;
    padding: 0 var(--space-4);
    border: 0;
    border-left: 1px solid var(--line-strong);
    border-radius: 0;
    background: var(--surface);
    box-shadow: none;
    font-size: var(--text-sm);
  }
  .seg button:first-child {
    border-left: 0;
  }
  .seg button.on {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-weight: 600;
  }
  .num {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-secondary);
  }
  .num input {
    width: 84px;
  }
  .swatch {
    flex: none;
    width: 26px;
    height: 22px;
    border-radius: 4px;
    border: 1px solid var(--line-strong);
  }
  select {
    min-width: 0;
  }
  .check {
    display: inline-flex;
    align-items: center;
    gap: var(--space-3);
  }
  .preview {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    width: 120px;
    height: 54px;
    border: 1.5px dashed var(--line-strong);
  }
  .preview.centered {
    justify-self: center;
  }
  .preview.outside {
    border: 1.5px solid var(--pv);
  }
  .preview i {
    border-right: 1px dashed var(--line);
    border-bottom: 1px dashed var(--line);
  }
  .preview.inner i {
    border-right: 1px solid var(--pv);
    border-bottom: 1px solid var(--pv);
  }
  .preview i:nth-child(3n) {
    border-right: 0;
  }
  .preview i:nth-child(n + 4) {
    border-bottom: 0;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
  }
</style>
