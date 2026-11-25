<script lang="ts">
  import Icon from "./Icon.svelte";

  let {
    count,
    onshow,
  }: {
    /** Changes that could not be saved; the notice above the list has the details. */
    count: number;
    /** Brings the notice above the message list into view. */
    onshow: () => void;
  } = $props();
</script>

<!-- The folder pane's pointer to the notice above the list, like Outlook's "Sync Issues" folder (mockup "mail-error"). -->
{#if count > 0}
  <button class="quiet couldnt-save" onclick={onshow} title="Show the changes that could not be saved">
    <Icon name="info" />
    <span class="label">Couldn't save</span>
    <span class="count">{count}</span>
  </button>
{/if}

<style>
  .couldnt-save {
    display: flex;
    justify-content: flex-start;
    width: calc(100% - 2 * var(--space-3));
    margin: var(--space-2) var(--space-3);
    min-height: var(--nav-row-h);
    padding: 0 var(--space-3);
    border-radius: var(--radius-sm);
    color: var(--danger);
    font-size: var(--text-md);
  }
  .couldnt-save:hover {
    color: var(--danger);
  }
  .label {
    flex: 1;
    text-align: start;
  }
  .count {
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    font-weight: var(--weight-strong);
  }
</style>
