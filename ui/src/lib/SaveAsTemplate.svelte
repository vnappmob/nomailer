<script lang="ts">
  /**
   * Asks for the name of a new template made from the message being
   * written (card ux-57, D62). The composer does the saving.
   */
  import { onMount } from "svelte";

  let {
    initial,
    error,
    busy,
    onsave,
    oncancel,
  }: {
    initial: string;
    error: string | null;
    busy: boolean;
    onsave: (name: string) => void;
    oncancel: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let name = $state(initial);
  let field: HTMLInputElement | undefined = $state();

  onMount(() => field?.select());

  function submit(event: Event) {
    event.preventDefault();
    onsave(name);
  }
</script>

<svelte:window onkeydown={(e) => {
  if (e.key === "Escape") {
    e.stopPropagation();
    oncancel();
  }
}} />

<div class="backdrop" role="dialog" aria-modal="true" aria-label="Save as template">
  <form class="dialog" onsubmit={submit}>
    <h2>Save as template</h2>
    <p class="hint">The subject, the text and the recipients are saved, without the signature. Templates are kept on the server and shown in Insert template.</p>
    <label>
      Name
      <input bind:this={field} bind:value={name} maxlength="100" />
    </label>
    {#if error}
      <p role="alert" class="error">{error}</p>
    {/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit" disabled={busy || name.trim() === ""}>{busy ? "Saving…" : "Save"}</button>
    </div>
  </form>
</div>

<style>
  .dialog {
    width: min(26rem, 92vw);
  }
  .hint {
    margin: 0 0 var(--space-4);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .error {
    margin: var(--space-3) 0 0;
    color: var(--danger);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-5);
  }
</style>
