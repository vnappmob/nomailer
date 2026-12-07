<script lang="ts">
  /**
   * Word count (card ux-97, D96; screen `cmpx-word-count`): a snapshot of the
   * message when the dialog opened, without the signature and the quoted
   * original unless "Include the original message" is ticked; the selection
   * alone when text is selected.
   */
  import { onMount } from "svelte";
  import type { WordCount } from "./findText.ts";

  let {
    count,
    selection,
    hasOriginal,
    onclose,
  }: {
    /** Counts the message, with or without the quoted original. */
    count: (includeOriginal: boolean) => WordCount;
    /** Only the selected text is counted. */
    selection: boolean;
    /** The body holds a quoted original. */
    hasOriginal: boolean;
    onclose: () => void;
  } = $props();

  let includeOriginal = $state(false);
  const n = $derived(count(includeOriginal));
  let closeButton: HTMLButtonElement | undefined = $state();
  const fmt = (v: number) => v.toLocaleString();

  onMount(() => closeButton?.focus());
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={selection ? "Word count (selection)" : "Word count"}
  tabindex="-1"
  onkeydown={(e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }}
>
  <div class="dialog dlg-s wc">
    <h2>{selection ? "Word count (selection)" : "Word count"}</h2>
    <dl>
      <dt>Words</dt>
      <dd>{fmt(n.words)}</dd>
      <dt>Characters (no spaces)</dt>
      <dd>{fmt(n.charactersNoSpaces)}</dd>
      <dt>Characters (with spaces)</dt>
      <dd>{fmt(n.characters)}</dd>
      <dt>Paragraphs</dt>
      <dd>{fmt(n.paragraphs)}</dd>
    </dl>
    {#if !selection}
      <label class="check"><input type="checkbox" bind:checked={includeOriginal} disabled={!hasOriginal} />Include the original message</label>
    {/if}
    <div class="buttons">
      <button bind:this={closeButton} class="primary" onclick={onclose}>Close</button>
    </div>
  </div>
</div>

<style>
  .wc {
    width: 360px;
  }
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 8px 16px;
    margin: 12px 0 14px;
    font-size: var(--text-md);
  }
  dt {
    color: var(--text-secondary);
  }
  dd {
    margin: 0;
    text-align: right;
    font-variant-numeric: tabular-nums;
    font-weight: 600;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: var(--text-md);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    margin-top: var(--dlg-foot-gap);
  }
</style>
