<script lang="ts">
  // The notice above a message body about its remote images (card ux-45,
  // D52), the same in the reader, each message of a conversation, the
  // message window and the `.eml` viewer.
  import type { Message } from "../bridge";
  import Icon from "./Icon.svelte";
  import { imageNotice, type ImageChoice } from "./remoteImages";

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
</style>
