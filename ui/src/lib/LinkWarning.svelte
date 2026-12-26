<script lang="ts">
  import { onMount } from "svelte";
  import type { MessageLink } from "../bridge";
  import Icon from "./Icon.svelte";
  import { WARNING_HINT, WARNING_TITLE, hostParts, reasonLines } from "./mailLinks";

  /**
   * The warning before a suspicious link of a message opens (card ux-101;
   * screens `lnk-warn-mismatch`, `lnk-warn-punycode`, `lnk-warn-junk`,
   * `lnk-warn-variants`). Don't open is the default: it has the focus, and
   * Escape and a click outside choose it. There is no "Don't ask again".
   */
  let {
    link,
    onopen,
    oncopy,
    onclose,
  }: {
    link: MessageLink;
    /** Open anyway: opens the real address in the system browser. */
    onopen: () => void;
    /** Copy link: copies the real address and closes. */
    oncopy: () => void;
    /** Don't open. */
    onclose: () => void;
  } = $props();

  let dontOpen = $state<HTMLButtonElement | null>(null);
  const opens = $derived(hostParts(link));
  const lines = $derived(reasonLines(link));
  const punycode = $derived(link.reasons.includes("punycode"));

  onMount(() => dontOpen?.focus());

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog dlg-s link-warning" role="alertdialog" aria-modal="true" aria-labelledby="lk-title" aria-describedby={lines.length ? "lk-why" : "lk-hint"}>
    <div class="head">
      <span class="ic"><Icon name="warning" size={18} /></span>
      <h2 id="lk-title">{WARNING_TITLE}</h2>
    </div>
    <div class="dest">
      {#if link.shownHost}
        <div class="row"><span class="label">Link text</span><span class="h">{link.shownHost}</span></div>
      {/if}
      <div class="row go">
        <span class="label">Opens</span>
        <span class="h"
          >{opens.sub}<b>{opens.reg}</b>{#if punycode}<span class="sub">Written as {link.asciiHost}</span>{/if}</span
        >
      </div>
      <div class="url selectable">{link.url}</div>
    </div>
    {#if lines.length}
      <ul class="why" id="lk-why">
        {#each lines as line, i (i)}<li><span>{line}</span></li>{/each}
      </ul>
    {/if}
    <p class="hint" id="lk-hint">{WARNING_HINT}</p>
    <div class="buttons">
      <button type="button" class="quiet copy" onclick={oncopy}>Copy link</button>
      <button type="button" onclick={onopen}>Open anyway</button>
      <button type="button" class="primary" bind:this={dontOpen} onclick={onclose}>Don't open</button>
    </div>
  </div>
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 14px;
  }
  h2 {
    margin: 0;
  }
  .ic {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--sun-soft);
    border: 1px solid var(--sun-line);
    color: var(--sun-text);
    flex: none;
  }
  .dest {
    display: grid;
    gap: 6px;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
  }
  .row {
    display: grid;
    grid-template-columns: 76px 1fr;
    gap: 10px;
    align-items: baseline;
  }
  .label {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .h {
    font-size: var(--text-md);
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }
  .row.go .h {
    font-size: var(--text-lg);
    color: var(--text);
  }
  .row.go .h b {
    font-weight: 700;
  }
  .sub {
    display: block;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
    margin-top: 2px;
    font-family: var(--font-mono, ui-monospace, Menlo, monospace);
  }
  .url {
    margin-top: 2px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
    font-family: var(--font-mono, ui-monospace, Menlo, monospace);
    font-size: var(--text-xs, 11px);
    line-height: 1.45;
    color: var(--text-tertiary);
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .why {
    list-style: none;
    margin: 14px 0 0;
    padding: 0;
    display: grid;
    gap: 8px;
  }
  .why li {
    display: grid;
    grid-template-columns: 14px 1fr;
    gap: 8px;
    font-size: var(--text-md);
    color: var(--text);
    line-height: 1.45;
  }
  .why li::before {
    content: "";
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--sun-text);
    margin: 7px 0 0 4px;
  }
  .hint {
    margin: 14px 0 0;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
  }
  .copy {
    margin-right: auto;
  }
</style>
