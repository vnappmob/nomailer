<script lang="ts">
  // The notice above a message body about its remote images (card ux-45,
  // D52), the same in the reader, each message of a conversation, the
  // message window and the `.eml` viewer.
  import type { Message } from "../bridge";
  import Icon from "./Icon.svelte";
  import { imageNotice, trackerLine, type ImageChoice } from "./remoteImages";

  let {
    message,
    failed = 0,
    compact = false,
    onchoose,
    onsettings,
  }: {
    message: Message;
    /** Images the frame could not load after they were allowed. */
    failed?: number;
    /** Smaller margins, for a message inside a conversation. */
    compact?: boolean;
    /** Loads the images of this message, or trusts its sender or domain. */
    onchoose?: (choice: ImageChoice) => void;
    /** Opens Settings, Privacy. */
    onsettings?: () => void;
  } = $props();

  const notice = $derived(imageNotice(message, failed, !!onchoose, !!onsettings));
  // Trackers stay blocked in every image state (card ux-60, D63).
  const trackers = $derived(trackerLine(message));
  let open = $state(false);
  const listId = `trackers-${Math.random().toString(36).slice(2)}`;
</script>

{#if notice.kind === "blocked"}
  <p class="notice blocked" class:compact>
    <Icon name="shield" /><span class="text">{notice.text}</span>
    {#if notice.choices.length > 0}
      <span class="actions">
        {#each notice.choices as c (c.choice)}
          <button class="quiet" onclick={() => (c.choice === "settings" ? onsettings?.() : onchoose?.(c.choice))}
            >{c.label}</button
          >
        {/each}
      </span>
    {/if}
  </p>
{:else if notice.kind === "junk"}
  <p class="notice blocked junk" class:compact><Icon name="shield" /><span class="text">{notice.text}</span></p>
{:else if notice.kind === "partial"}
  <p class="partial" class:compact>{notice.text}</p>
{/if}
{#if trackers}
  <div class="trackers" class:compact>
    <p class="line">
      <Icon name="shield" size={12} /><span class="count">{trackers.text}</span>
      {#if trackers.hosts.length > 0}
        <button
          class="quiet toggle"
          aria-expanded={open}
          aria-controls={listId}
          aria-label={open ? "Hide the blocked trackers" : "Show the blocked trackers"}
          onclick={() => (open = !open)}>{open ? "Hide" : "Show"}</button
        >
      {/if}
    </p>
    {#if open}
      <ul class="hosts" id={listId}>
        {#each trackers.hosts as host (host)}
          <li>{host}</li>
        {/each}
        {#if trackers.more > 0}
          <li class="more">and {trackers.more} more</li>
        {/if}
      </ul>
    {/if}
  </div>
{/if}

<style>
  .blocked {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin: 0 var(--space-6) var(--space-4);
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-sm);
  }
  .actions {
    display: inline-flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .partial {
    margin: 0 var(--space-6) var(--space-3);
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .compact.blocked {
    margin: 0 var(--space-5) var(--space-3);
    padding: var(--space-2) var(--space-3);
  }
  .compact.partial {
    margin: 0 var(--space-5) var(--space-2);
  }
  .trackers {
    margin: 0 var(--space-6) var(--space-3);
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .trackers.compact {
    margin: 0 var(--space-5) var(--space-2);
  }
  .line {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
  }
  .toggle {
    font-size: var(--text-sm);
  }
  .hosts {
    margin: var(--space-1) 0 0;
    padding: 0 0 0 calc(12px + var(--space-2));
    list-style: none;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }
  .hosts li {
    overflow-wrap: anywhere;
  }
  .more {
    color: var(--text-tertiary);
  }
</style>
