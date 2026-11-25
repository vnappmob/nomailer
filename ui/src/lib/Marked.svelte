<script lang="ts">
  import { highlight } from "./searchFilters";

  /**
   * Text with the words of a search marked (card p2-20). The text is rendered
   * as text, never as markup, so mail content cannot inject anything.
   */
  let { text, words }: { text: string; words: string[] } = $props();

  const parts = $derived(highlight(text, words));
</script>

{#each parts as part}{#if part.match}<mark>{part.text}</mark>{:else}{part.text}{/if}{/each}

<style>
  mark {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    border-radius: 2px;
    padding: 0 1px;
    margin: 0 -1px;
  }
</style>
