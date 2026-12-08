<script lang="ts">
  import { onMount } from "svelte";

  /**
   * Asks whether moving or deleting a meeting the user organizes should be
   * sent to its attendees, as Outlook does. Sending is the default; the
   * message waits in the queue while offline.
   */
  let {
    action,
    title,
    attendees,
    change = null,
    onchoose,
    oncancel,
  }: {
    action: "move" | "delete";
    title: string;
    attendees: number;
    /** The new and the old time of a move or a change of length (card ux-114). */
    change?: { now: string; was: string } | null;
    /** `true`: send the update or cancellation; `false`: change only the user's calendar. */
    onchoose: (notify: boolean) => void;
    oncancel: () => void;
  } = $props();

  let send = $state<HTMLButtonElement | null>(null);
  onMount(() => send?.focus());

  const who = $derived(attendees === 1 ? "1 attendee" : `${attendees} attendees`);
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={(e) => e.key === "Escape" && oncancel()}>
  <div class="dialog dlg-s" role="dialog" aria-modal="true" aria-labelledby="notify-title">
    <h2 id="notify-title">{action === "delete" ? "Cancel meeting" : "Send the update?"}</h2>
    <p class="muted">
      {#if action === "delete"}
        “{title || "(No title)"}” is a meeting you organise. {who} get a cancellation.
      {:else}
        “{title || "(No title)"}” is a meeting you organise. Send the new time to {who}?
      {/if}
    </p>
    {#if change && action === "move"}
      <div class="was">
        <span>New</span><b>{change.now}</b>
        <span>Was</span><s>{change.was}</s>
      </div>
    {/if}
    <p class="muted">Works offline: sent when you reconnect.</p>
    <div class="buttons">
      <button type="button" onclick={oncancel}>{action === "delete" ? "Keep the meeting" : "Cancel"}</button>
      <button type="button" onclick={() => onchoose(false)}>{action === "delete" ? "Delete without sending" : "Don't send"}</button>
      <button bind:this={send} type="button" class="primary" class:danger={action === "delete"} onclick={() => onchoose(true)}>
        {action === "delete" ? "Send cancellation" : "Send update"}
      </button>
    </div>
  </div>
</div>

<style>
  p {
    margin: 0;
    font-size: var(--text-md);
  }
  .was {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--space-2) var(--space-5);
    margin: var(--space-4) 0;
    font-size: var(--text-sm);
  }
  .was span {
    color: var(--text-tertiary);
  }
  .was s {
    color: var(--text-tertiary);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
    flex-wrap: wrap;
  }
</style>
