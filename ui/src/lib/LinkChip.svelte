<script lang="ts">
  import Icon from "./Icon.svelte";
  import { CHECK_PILL, chipText } from "./mailLinks";
  import type { HoveredLink } from "./linkHover";

  /**
   * The real destination of the link under the pointer or focused in a
   * message (card ux-101; screens `lnk-hover`, `lnk-hover-suspicious`): a
   * chip at the bottom left of `anchor` (the reading pane, the conversation
   * or the message window), at the bottom right when the link is in that
   * corner. Shown at once, gone when the pointer leaves the link.
   */
  let {
    hovered,
    anchor,
  }: {
    hovered: HoveredLink | null;
    anchor: HTMLElement | null | undefined;
  } = $props();

  const CHIP_HEIGHT = 26;
  const LEFT = 12;
  const BOTTOM = 10;

  const text = $derived(hovered ? chipText(hovered.href) : null);

  const place = $derived.by(() => {
    if (!hovered || !text || !anchor) return null;
    const box = anchor.getBoundingClientRect();
    const top = box.bottom - BOTTOM - CHIP_HEIGHT;
    // The chip never covers the link: a link in the bottom-left corner
    // moves it to the right.
    const r = hovered.rect;
    const right = r.bottom > top && r.left < box.left + box.width / 2;
    return { top, left: box.left + LEFT, width: box.width - 2 * LEFT, right };
  });
</script>

{#if text && place}
  <div
    class="chip"
    class:sus={text.suspicious}
    class:right={place.right}
    role="status"
    data-link-chip
    style:top="{place.top}px"
    style:left="{place.left}px"
    style:max-width="{place.width}px"
    style:--chip-span="{place.width}px"
  >
    <Icon name={text.suspicious ? "warning" : "link"} size={14} />
    <span class="u"
      >{text.before}{#if text.host}{text.host.sub}<b>{text.host.reg}</b>{/if}{text.after}</span
    >
    {#if text.suspicious}<span class="tag">{CHECK_PILL}</span>{/if}
  </div>
{/if}

<style>
  .chip {
    position: fixed;
    z-index: 20;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 10px;
    background: var(--surface-raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    box-shadow: var(--shadow-2);
    font-size: var(--text-sm);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    pointer-events: none;
  }
  /* Bottom right: the same span, the chip pushed to its end. */
  .chip.right {
    transform: translateX(calc(var(--chip-span) - 100%));
  }
  .chip :global(svg) {
    flex: none;
  }
  .u {
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .u b {
    color: var(--text);
    font-weight: 650;
  }
  .chip.sus {
    border-color: var(--sun-line);
  }
  .chip.sus :global(svg) {
    color: var(--sun-text);
  }
  .tag {
    flex: none;
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--sun-soft);
    border: 1px solid var(--sun-line);
    color: var(--sun-text);
    font-weight: 600;
  }
</style>
