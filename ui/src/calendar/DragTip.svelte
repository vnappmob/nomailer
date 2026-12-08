<script lang="ts">
  /** The live label beside the pointer while a drag is going on (card ux-114): tooltip style, one or two lines. */
  let { a, b, left, top, flip = false }: { a: string; b?: string; left: number; top: number; flip?: boolean } = $props();
</script>

<div class="drag-tip" class:flip style:left="{left}px" style:top="{top}px" role="status">
  {a}{#if b}<small>{b}</small>{/if}
</div>

<style>
  .drag-tip {
    position: absolute;
    z-index: 12;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--text);
    color: var(--surface);
    box-shadow: var(--shadow-2);
    font-size: var(--text-xs);
    font-weight: 600;
    line-height: 1.35;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
    pointer-events: none;
  }
  .flip {
    transform: translateX(-100%);
  }
  small {
    display: block;
    font-weight: 500;
    opacity: 0.8;
  }
</style>
