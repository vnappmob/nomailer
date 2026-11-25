<script lang="ts">
  import { onMount } from "svelte";
  import type { Scope } from "../bridge";

  /**
   * Asks which events of a series an edit or a deletion is for, as Outlook
   * does. "This event" is chosen by default, the safest choice; arrow keys
   * change the choice, Enter is OK and Escape is Cancel.
   */
  let {
    action,
    title,
    day,
    onchoose,
    oncancel,
  }: {
    action: "open" | "delete";
    title: string;
    /** The occurrence's day, for the descriptions. */
    day: string;
    onchoose: (scope: Scope) => void;
    oncancel: () => void;
  } = $props();

  let scope = $state<Scope>("occurrence");
  let first = $state<HTMLInputElement | null>(null);
  onMount(() => first?.focus());

  const verb = $derived(action === "delete" ? "Delete" : "Change");
  const options = $derived<{ value: Scope; label: string; text: string }[]>([
    { value: "occurrence", label: action === "delete" ? "Delete this event" : "Just this event", text: `${day} only` },
    { value: "following", label: "This and following events", text: `From ${day}; earlier events stay` },
    { value: "series", label: "All events in the series", text: `Every “${title || "(No title)"}”, including past ones` },
  ]);

  function submit(e: SubmitEvent) {
    e.preventDefault();
    onchoose(scope);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={(e) => e.key === "Escape" && oncancel()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="scope-title">
  <form onsubmit={submit}>
    <h2 id="scope-title">{verb} recurring event</h2>
    <p class="muted">“{title || "(No title)"}” repeats. Which events should this apply to?</p>
    <fieldset>
      <legend class="visually-hidden">{verb}</legend>
      {#each options as o, i (o.value)}
        <label class="option" class:chosen={scope === o.value}>
          {#if i === 0}
            <input bind:this={first} type="radio" name="scope" value={o.value} bind:group={scope} />
          {:else}
            <input type="radio" name="scope" value={o.value} bind:group={scope} />
          {/if}
          <span><strong>{o.label}</strong><small>{o.text}</small></span>
        </label>
      {/each}
    </fieldset>
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" class:danger={action === "delete"} type="submit">OK</button>
    </div>
  </form>
  </div>
</div>

<style>
  .dialog {
    width: min(30rem, 92vw);
  }
  p {
    margin: 0 0 var(--space-4);
    font-size: var(--text-md);
  }
  fieldset {
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    padding: 0;
    margin: 0;
    overflow: hidden;
  }
  .option {
    display: flex;
    gap: var(--space-4);
    align-items: flex-start;
    padding: var(--space-4);
    border-top: 1px solid var(--line);
  }
  .option:first-of-type {
    border-top: 0;
  }
  .option.chosen {
    background: var(--accent-soft);
  }
  .option span {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  strong {
    font-weight: var(--weight-medium);
  }
  small {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-5);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
