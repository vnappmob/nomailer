<script lang="ts">
  import { unsavedTitle, type UnsavedChange } from "./syncStatus";

  let {
    items,
    onretry,
    ondiscard,
  }: {
    items: UnsavedChange[];
    onretry: (item: UnsavedChange) => void;
    ondiscard: (item: UnsavedChange) => void;
  } = $props();
</script>

<!-- Changes the server refused, above the message list (mockup "mail-error"). -->
{#if items.length > 0}
  <section id="unsaved-changes" class="unsaved" tabindex="-1" aria-label={unsavedTitle(items.length)}>
    <span class="dot" aria-hidden="true"></span>
    <div class="body">
      {#if items.length === 1 && items[0]}
        {@const only = items[0]}
        <p><strong>{unsavedTitle(1)}:</strong> {only.text}</p>
        {@render actions(only)}
      {:else}
        <p><strong>{unsavedTitle(items.length)}.</strong></p>
        <ul>
          {#each items as item (item.key)}
            <li>
              <p>{item.text}</p>
              {@render actions(item)}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </section>
{/if}

{#snippet actions(item: UnsavedChange)}
  <div class="buttons">
    <button onclick={() => onretry(item)}>Retry</button>
    <button onclick={() => ondiscard(item)}>Discard</button>
  </div>
{/snippet}

<style>
  .unsaved {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    margin: var(--space-3) var(--space-3) 0;
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--sun-line);
    border-radius: var(--radius-md);
    background: var(--sun-soft);
    color: var(--sun-text);
    font-size: var(--text-sm);
    max-height: 40%;
    overflow: auto;
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    margin-top: 5px;
    border-radius: var(--radius-full);
    border: 1.5px solid var(--sun-text);
  }
  .body {
    flex: 1;
    min-width: 0;
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  strong {
    font-weight: var(--weight-strong);
  }
  ul {
    list-style: none;
    margin: var(--space-2) 0 0;
    padding: 0;
  }
  li + li {
    margin-top: var(--space-3);
  }
  .buttons {
    display: flex;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
  button {
    min-height: var(--control-h-sm);
    padding: 0 var(--space-3);
    font-size: var(--text-sm);
  }
</style>
