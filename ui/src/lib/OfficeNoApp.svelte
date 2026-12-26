<script lang="ts">
  import { onMount } from "svelte";
  import { officeKindText, OPEN_HERE } from "./officeFiles";

  /**
   * "No app can open this file" (card ux-142, screen `office-no-app`): the
   * system has no app for an Office file that was to be opened in one. The
   * main button opens it in NoMailer, once; the setting stays. For a file
   * NoMailer cannot show it is Save….
   */
  let {
    name,
    onsave,
    onopenhere,
    onclose,
  }: {
    name: string;
    onsave: () => void;
    /** Left out for a file NoMailer cannot show. */
    onopenhere?: () => void;
    onclose: () => void;
  } = $props();

  let main = $state<HTMLButtonElement | null>(null);
  onMount(() => main?.focus());

  function keys(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    onclose();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog dlg-s" role="alertdialog" aria-modal="true" aria-labelledby="no-app-title" aria-describedby="no-app-text">
    <h2 id="no-app-title">No app can open this file</h2>
    <p id="no-app-text">
      This computer has no app for {officeKindText(name)}.
      {#if onopenhere}You can open <b>{name}</b> in NoMailer, or save it.{:else}You can save it instead.{/if}
    </p>
    <div class="buttons">
      <button type="button" onclick={onclose}>Cancel</button>
      {#if onopenhere}
        <button type="button" onclick={onsave}>Save…</button>
        <button type="button" class="primary" bind:this={main} onclick={onopenhere}>{OPEN_HERE}</button>
      {:else}
        <button type="button" class="primary" bind:this={main} onclick={onsave}>Save…</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2 {
    margin: 0;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
  p {
    margin: 0;
    color: var(--text-secondary);
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  b {
    color: var(--text);
  }
</style>
