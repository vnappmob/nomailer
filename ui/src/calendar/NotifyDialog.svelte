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
    onchoose,
    oncancel,
  }: {
    action: "move" | "delete";
    title: string;
    attendees: number;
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
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="notify-title">
    <h2 id="notify-title">{action === "delete" ? "Cancel meeting" : "Send the update?"}</h2>
    <p class="muted">
      {#if action === "delete"}
        “{title || "(No title)"}” is a meeting you organise. {who} get a cancellation.
      {:else}
        “{title || "(No title)"}” is a meeting you organise. Send the new time to {who}?
      {/if}
      Works offline: sent when you reconnect.
    </p>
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
  .dialog {
    width: min(32rem, 92vw);
  }
  p {
    margin: 0;
    font-size: var(--text-md);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-5);
    flex-wrap: wrap;
  }
</style>
