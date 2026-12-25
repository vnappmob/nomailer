<script lang="ts">
  import type { Message } from "../bridge";
  import { linkTarget } from "./textLinks";

  /**
   * The text of a message without HTML, its addresses as links when the core
   * found some (card ux-140). Goes into a `pre` with the action `textLinks`,
   * which handles hover, clicks and copying. The text is only ever put into
   * text nodes. The links are spans, so that a drag inside one selects text as
   * it does beside it (see `textLinks.ts`).
   */
  let { message }: { message: Message } = $props();
</script>

{#if message.textSegments}{#each message.textSegments as part, i (i)}{#if part.href}<span data-text-link role="link" tabindex="0" use:linkTarget={part.href}>{part.text}</span>{:else}{part.text}{/if}{/each}{:else}{message.text ?? ""}{/if}

<style>
  [data-text-link] {
    cursor: pointer;
    color: var(--link);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  [data-text-link]:hover {
    text-decoration-thickness: 2px;
  }
</style>
