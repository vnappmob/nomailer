<script lang="ts">
  import type { RefusedPimChange } from "../bridge/types";
  import Icon from "./Icon.svelte";
  import { invitationLine } from "./refusedPim";

  let {
    refused,
    saving = false,
    ondismiss,
  }: {
    /** The refused answer to this meeting. */
    refused: RefusedPimChange;
    /** A new answer is waiting for the queue. */
    saving?: boolean;
    ondismiss: () => void;
  } = $props();

  const line = $derived(invitationLine(refused));
</script>

<!-- The last answer to this meeting was refused (card ux-87, mockup `mail-invitation-answer-refused`); the same line in the event popover. -->
<div class="refused-answer" class:saving role="status" data-refused-answer>
  <Icon name="info" size={14} />
  {#if saving}
    <div>Saving your answer…</div>
  {:else}
    <div><b>{line.head}</b> {line.text}</div>
    <button class="link" onclick={ondismiss}>Dismiss</button>
  {/if}
</div>

<style>
  .refused-answer {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    padding: var(--space-2) 10px;
    border-radius: var(--radius-md);
    background: var(--danger-soft);
    border: 1px solid color-mix(in srgb, var(--danger) 35%, transparent);
    color: var(--text);
    font-size: var(--text-sm);
    line-height: 1.45;
    max-width: 560px;
  }
  .refused-answer > :global(svg) {
    color: var(--danger);
    flex: none;
    margin-top: 2px;
  }
  .refused-answer.saving {
    background: var(--surface-sunken);
    border-color: var(--line);
  }
  .refused-answer.saving > :global(svg) {
    color: var(--text-tertiary);
  }
  div {
    flex: 1;
    min-width: 0;
  }
  b {
    color: var(--danger);
    font-weight: 650;
  }
  .link {
    flex: none;
    font-weight: var(--weight-strong);
  }
</style>
