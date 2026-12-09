<script lang="ts">
  /** The live label beside the pointer while a drag is going on (card ux-114): tooltip style, one or two lines. */
  let { a, b, left, top, flip = false }: { a: string; b?: string; left: number; top: number; flip?: boolean } = $props();
</script>

<!-- Placed by a transform, so following the pointer moves a layer and lays nothing out (card ux-115). -->
<div class="drag-tip" style:transform="translate({left}px, {top}px){flip ? ' translateX(-100%)' : ''}" role="status">
  {a}{#if b}<small>{b}</small>{/if}
</div>

<style>
  .drag-tip {
    position: absolute;
    left: 0;
    top: 0;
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
  small {
    display: block;
    font-weight: 500;
    opacity: 0.8;
  }
</style>
