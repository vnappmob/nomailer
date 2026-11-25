<script lang="ts">
  import { onMount } from "svelte";
  import type { FollowUpTarget } from "../bridge";
  import DateField from "./DateField.svelte";
  import DateTimeField from "./DateTimeField.svelte";
  import { customTarget, isoDay } from "./followup";

  /**
   * The follow-up menu's Custom… dialog (card p4-23): a due date and an
   * optional reminder date and time. See "Follow-up flags" in
   * docs/06-design-system.md.
   */
  let {
    due: initialDue = null,
    onset,
    oncancel,
  }: {
    /** The current due date, `YYYY-MM-DD`. */
    due?: string | null;
    onset: (target: FollowUpTarget) => void;
    oncancel: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let due = $state(initialDue ?? isoDay(new Date()));
  let remindOn = $state(false);
  // svelte-ignore state_referenced_locally
  let remind = $state(`${initialDue ?? isoDay(new Date())}T09:00`);
  let dialog = $state<HTMLDivElement | null>(null);

  const result = $derived(customTarget(due, remindOn ? remind : null));
  const problem = $derived("error" in result ? result.error : null);

  onMount(() => dialog?.querySelector<HTMLInputElement>("input")?.focus());

  function set() {
    if ("target" in result) onset(result.target);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={(e) => e.key === "Escape" && oncancel()}>
  <div class="dialog" bind:this={dialog} role="dialog" aria-modal="true" aria-labelledby="follow-up-title">
    <h2 id="follow-up-title">Custom follow-up</h2>
    <div class="row">
      <span class="label">Due date</span>
      <DateField bind:value={due} label="Due date" />
    </div>
    <label class="check"><input type="checkbox" bind:checked={remindOn} />Remind me</label>
    {#if remindOn}
      <div class="row">
        <DateTimeField bind:value={remind} label="Reminder" />
      </div>
    {/if}
    {#if problem}<p class="error" role="alert">{problem}</p>{/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="button" class="primary" onclick={set} disabled={problem !== null}>Set follow-up</button>
    </div>
  </div>
</div>

<style>
  .dialog {
    width: min(24rem, 92vw);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-bottom: var(--space-3);
  }
  .label {
    min-width: 5rem;
    color: var(--text-secondary);
    font-size: var(--text-md);
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
    font-size: var(--text-md);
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
