<script lang="ts">
  import { onMount } from "svelte";
  import DateTimeField from "./DateTimeField.svelte";
  import { isoDay } from "./followup";
  import { customSnooze } from "./snooze";

  /**
   * The Snooze menu's "Choose a date…" dialog (card ux-56): a date and a
   * time, in the future. See "Snooze and pin" in docs/06-design-system.md.
   */
  let {
    onset,
    oncancel,
  }: {
    /** The chosen time, in seconds since the Unix epoch. */
    onset: (at: number) => void;
    oncancel: () => void;
  } = $props();

  const tomorrow = new Date();
  tomorrow.setDate(tomorrow.getDate() + 1);
  let value = $state(`${isoDay(tomorrow)}T08:00`);
  let dialog = $state<HTMLDivElement | null>(null);

  const result = $derived(customSnooze(value, new Date()));
  const problem = $derived("error" in result ? result.error : null);

  onMount(() => dialog?.querySelector<HTMLInputElement>("input")?.focus());

  function set() {
    if ("at" in result) onset(result.at);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={(e) => e.key === "Escape" && oncancel()}>
  <div class="dialog" bind:this={dialog} role="dialog" aria-modal="true" aria-labelledby="snooze-title">
    <h2 id="snooze-title">Snooze until</h2>
    <p class="hint">The message leaves this folder and comes back to the Inbox, unread, at this time.</p>
    <div class="row">
      <DateTimeField bind:value label="Snooze until" />
    </div>
    {#if problem}<p class="error" role="alert">{problem}</p>{/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="button" class="primary" onclick={set} disabled={problem !== null}>Snooze</button>
    </div>
  </div>
</div>

<style>
  .dialog {
    width: min(24rem, 92vw);
  }
  .hint {
    margin: 0 0 var(--space-3);
    color: var(--text-secondary);
    font-size: var(--text-md);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-bottom: var(--space-3);
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: var(--text-md);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-5);
  }
</style>
