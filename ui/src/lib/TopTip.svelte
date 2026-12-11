<script lang="ts">
  import { tick } from "svelte";

  /**
   * A small tooltip drawn in the top layer (card ux-79), like the bubble of
   * `HelpTip`: no pane's overflow clips it, so an address longer than the
   * folder pane still shows whole. The owner decides when it is open and
   * passes the element it hangs under; it is placed with fixed coordinates,
   * kept inside the window, and carries no focus or pointer events itself.
   */
  let {
    anchor,
    open,
    text,
    align = "left",
    side = "below",
    id,
  }: {
    anchor: HTMLElement | null;
    open: boolean;
    text: string;
    /** Which edge of the anchor the tooltip lines up with. */
    align?: "left" | "right";
    /** Where the tooltip goes when there is room; the other side otherwise. */
    side?: "below" | "above";
    id?: string;
  } = $props();

  let pop = $state<HTMLElement | null>(null);
  let place = $state<{ left: number; top: number } | null>(null);
  const EDGE = 8;
  const GAP = 4;
  const POPOVER = typeof HTMLElement !== "undefined" && "showPopover" in HTMLElement.prototype;

  function setTopLayer(node: HTMLElement, on: boolean) {
    if (!POPOVER) return;
    const isOpen = node.matches(":popover-open");
    if (on && !isOpen) node.showPopover();
    else if (!on && isOpen) node.hidePopover();
  }

  async function position() {
    await tick();
    if (!anchor || !pop) return;
    setTopLayer(pop, true);
    const q = anchor.getBoundingClientRect();
    const width = pop.offsetWidth;
    const height = pop.offsetHeight;
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    let left = align === "right" ? q.right - width : q.left;
    left = Math.max(EDGE, Math.min(left, vw - EDGE - width));
    const below = q.bottom + GAP;
    const above = q.top - GAP - height;
    const top =
      side === "above" && above >= EDGE
        ? above
        : below + height <= vh - EDGE
          ? below
          : Math.max(EDGE, above);
    place = { left, top };
  }

  $effect(() => {
    if (open) void position();
    else {
      place = null;
      if (pop) setTopLayer(pop, false);
    }
  });
</script>

<svelte:window onresize={() => open && void position()} onscrollcapture={() => open && void position()} />

<span
  class="tip"
  class:shown={open && place !== null}
  class:measuring={open && place === null}
  role="tooltip"
  popover="manual"
  {id}
  bind:this={pop}
  style:left={place ? `${place.left}px` : undefined}
  style:top={place ? `${place.top}px` : undefined}>{text}</span
>

<style>
  .tip {
    display: none;
    position: fixed;
    inset: auto;
    margin: 0;
    left: 0;
    top: 0;
    overflow: visible;
    z-index: 2000;
    box-sizing: border-box;
    max-width: calc(100vw - 16px);
    padding: 5px 8px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    box-shadow: var(--shadow-2);
    color: var(--text);
    font-size: var(--text-xs);
    font-weight: 400;
    line-height: 1.3;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    text-align: left;
    pointer-events: none;
  }
  .tip.measuring {
    display: block;
    visibility: hidden;
  }
  .tip.shown {
    display: block;
  }
</style>
