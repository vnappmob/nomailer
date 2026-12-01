<script lang="ts">
  import Icon from "./Icon.svelte";

  /**
   * The arrow before a folder name (card ux-69): a down arrow when the folder
   * is open, a right arrow when closed, and an empty slot of the same width
   * when it has no subfolders, so names stay aligned. Pressing it opens or
   * closes the folder and does not select it. It is hidden from assistive
   * technology: the folder's own row carries `aria-expanded`.
   */
  let {
    hasChildren,
    open,
    ontoggle,
  }: { hasChildren: boolean; open: boolean; ontoggle: () => void } = $props();
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events (the row handles the arrow keys) -->
<span
  class="ftw"
  class:has={hasChildren}
  data-twisty={hasChildren ? (open ? "open" : "closed") : undefined}
  aria-hidden="true"
  onpointerdown={(e) => hasChildren && e.stopPropagation()}
  ondblclick={(e) => hasChildren && e.stopPropagation()}
  onclick={(e) => {
    if (!hasChildren) return;
    e.stopPropagation();
    ontoggle();
  }}
>{#if hasChildren}<Icon name={open ? "chevronDown" : "chevronRight"} size={10} />{/if}</span>

<style>
  .ftw {
    flex: none;
    width: 12px;
    height: 16px;
    display: inline-grid;
    place-items: center;
    margin-right: -5px;
    color: var(--text-tertiary);
    border-radius: 3px;
  }
  .ftw.has {
    cursor: pointer;
  }
  .ftw.has:hover {
    color: var(--text-secondary);
    background: var(--surface-hover);
  }
</style>
