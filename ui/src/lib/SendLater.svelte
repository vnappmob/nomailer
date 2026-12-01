<script lang="ts">
  import { onMount } from "svelte";
  import DateTimeField from "./DateTimeField.svelte";
  import { fromLocalInput, toLocalInput } from "./format";
  import { customTimeProblem, describeWhen, sendPresets } from "./sendLater";

  /**
   * The Send later dialog (card p4-13): the presets of the Send menu and a
   * date and time of the user's own. A server that can hold the message
   * keeps it and sends it at that time; otherwise nomailer does, and has to
   * be running then. `limit` is the longest hold in seconds the server
   * accepts, or null when it cannot hold messages.
   */
  let {
    limit,
    onschedule,
    oncancel,
  }: {
    limit: number | null;
    /** The chosen release time, in seconds since the epoch. */
    onschedule: (seconds: number) => void;
    oncancel: () => void;
  } = $props();

  // A preset is chosen for the time the dialog opened.
  // svelte-ignore state_referenced_locally
  const opened = new Date();
  // svelte-ignore state_referenced_locally
  const presets = sendPresets(opened, limit);
  let custom = $state(toLocalInput(opened.getTime() + 3600_000).slice(0, 14) + "00");
  let chosen = $state<string>("custom");
  let dialog = $state<HTMLDivElement | null>(null);

  const customAt = $derived(fromLocalInput(custom));
  const problem = $derived(chosen === "custom" ? customTimeProblem(customAt, new Date(), limit) : null);

  onMount(() => dialog?.querySelector<HTMLButtonElement>("button[role=radio]")?.focus());

  function schedule() {
    const preset = presets.find((p) => p.id === chosen);
    const at = preset ? preset.at : customAt;
    if (at === null || problem) return;
    onschedule(Math.floor(at / 1000));
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={(e) => e.key === "Escape" && oncancel()}>
  <div class="dialog" bind:this={dialog} role="dialog" aria-modal="true" aria-labelledby="send-later-title">
    <h2 id="send-later-title">Send later</h2>
    <p class="muted">
      {#if limit !== null}
        The server keeps the message and sends it at that time, even if NoMailer is closed.
      {:else}
        This server cannot hold messages. NoMailer sends the message at that time, so it must be running then; if it is not, the message goes out the next time it runs.
      {/if}
    </p>
    <div class="choices" role="radiogroup" aria-label="Send time">
      {#each presets as p (p.id)}
        <button
          type="button"
          role="radio"
          aria-checked={chosen === p.id}
          class:on={chosen === p.id}
          onclick={() => (chosen = p.id)}
          ondblclick={schedule}
          data-preset={p.id}
        >
          <span>{p.label}</span><span class="when muted">{describeWhen(Math.floor(p.at / 1000), opened)}</span>
        </button>
      {/each}
      <button type="button" role="radio" aria-checked={chosen === "custom"} class:on={chosen === "custom"} onclick={() => (chosen = "custom")} data-preset="custom">
        <span>Pick a date and time</span>
      </button>
    </div>
    {#if chosen === "custom"}
      <div class="custom">
        <DateTimeField bind:value={custom} label="Send" />
      </div>
      {#if problem}<p class="error" role="alert">{problem}</p>{/if}
    {/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="button" class="primary" onclick={schedule} disabled={problem !== null}>Schedule send</button>
    </div>
  </div>
</div>

<style>
  .dialog {
    width: min(26rem, 92vw);
  }
  p {
    margin: 0 0 var(--space-4);
    font-size: var(--text-md);
  }
  .choices {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .choices button {
    display: flex;
    justify-content: space-between;
    align-items: center;
    width: 100%;
    text-align: left;
  }
  .choices button.on {
    border-color: var(--accent);
    background: var(--accent-soft, var(--surface));
  }
  .when {
    font-size: var(--text-sm);
  }
  .custom {
    margin-top: var(--space-3);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-5);
  }
</style>
