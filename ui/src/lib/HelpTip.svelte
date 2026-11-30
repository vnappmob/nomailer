<script lang="ts">
  import { onDestroy, tick } from "svelte";

  /**
   * A [?] that shows a short explanation (approved design, card p5-09): it
   * opens on hover, on Tab focus and on click (a click focuses it); Escape
   * or moving focus away closes it. The text is fixed UI copy or a reason
   * the core wrote, shown as text.
   *
   * The bubble is a manual popover, so it is drawn in the top layer above
   * any dialog and no scroll area or overflow clips it, while it stays in
   * place in the document (its accessible name and tests find it where it
   * was). It is placed with fixed coordinates from the [?]'s box: below (or
   * above with `up`), flipped when there is no room, kept inside the window
   * horizontally. Without the popover API it falls back to the same fixed
   * placement in place.
   */
  let {
    label,
    text,
    align = "left",
    up = false,
  }: {
    /** The accessible name of the button. */
    label: string;
    text: string;
    /** Which edge of the [?] the bubble lines up with. */
    align?: "left" | "right";
    /** Open above the [?] instead of below. */
    up?: boolean;
  } = $props();

  let open = $state(false);
  let hovering = $state(false);
  let trigger = $state<HTMLElement | null>(null);
  let pop = $state<HTMLElement | null>(null);
  let place = $state<{ left: number; top: number; above: boolean } | null>(null);
  let shown = $derived(open || hovering);
  const id = `help-${Math.random().toString(36).slice(2, 10)}`;
  /** Room kept between the bubble and the window's edges, and the gap to the [?]. */
  const EDGE = 8;
  const GAP = 6;
  let leaveTimer: ReturnType<typeof setTimeout> | undefined;

  const POPOVER = typeof HTMLElement !== "undefined" && "showPopover" in HTMLElement.prototype;

  function setTopLayer(node: HTMLElement, on: boolean) {
    if (!POPOVER) return;
    const isOpen = node.matches(":popover-open");
    if (on && !isOpen) node.showPopover();
    else if (!on && isOpen) node.hidePopover();
  }

  async function position() {
    await tick();
    if (!trigger || !pop) return;
    setTopLayer(pop, true);
    const q = trigger.getBoundingClientRect();
    const width = pop.offsetWidth;
    const height = pop.offsetHeight;
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    let left = align === "right" ? q.right + 10 - width : q.left - 10;
    left = Math.max(EDGE, Math.min(left, vw - EDGE - width));
    const below = q.bottom + GAP;
    const above = q.top - GAP - height;
    const fitsBelow = below + height <= vh - EDGE;
    const fitsAbove = above >= EDGE;
    const goUp = up ? fitsAbove || !fitsBelow : !fitsBelow && fitsAbove;
    const top = goUp ? above : Math.max(EDGE, Math.min(below, vh - EDGE - height));
    place = { left, top, above: goUp };
  }

  $effect(() => {
    if (shown) void position();
    else {
      place = null;
      if (pop) setTopLayer(pop, false);
    }
  });

  function onWindowChange() {
    if (shown) void position();
  }

  function enter() {
    clearTimeout(leaveTimer);
    hovering = true;
  }

  function leave() {
    // The pointer may be crossing the gap between the [?] and the bubble.
    clearTimeout(leaveTimer);
    leaveTimer = setTimeout(() => (hovering = false), 120);
  }

  onDestroy(() => clearTimeout(leaveTimer));

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape" && open) {
      // Closes the tip only, not the dialog around it.
      e.stopPropagation();
      e.preventDefault();
      open = false;
      hovering = false;
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      open = !open;
    }
  }
</script>

<svelte:window onresize={onWindowChange} onscrollcapture={onWindowChange} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<span class="help" class:open={shown} onpointerenter={enter} onpointerleave={leave}>
  <span
    class="q"
    bind:this={trigger}
    tabindex="0"
    role="button"
    aria-label={label}
    aria-describedby={id}
    aria-expanded={open}
    onclick={() => (open = !open)}
    onfocus={() => (open = true)}
    onblur={() => (open = false)}
    onkeydown={keydown}>?</span
  >
  <span
    class="pop"
    class:shown={shown && place !== null}
    class:measuring={shown && place === null}
    class:above={place?.above}
    role="tooltip"
    popover="manual"
    {id}
    bind:this={pop}
    style:left={place ? `${place.left}px` : undefined}
    style:top={place ? `${place.top}px` : undefined}>{text}</span
  >
</span>

<style>
  .help {
    position: relative;
    display: inline-flex;
    vertical-align: middle;
    margin-left: 4px;
    flex: none;
  }
  .q {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 10.5px;
    font-weight: 700;
    line-height: 1;
    color: var(--text-secondary);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--line-strong);
    cursor: help;
    user-select: none;
  }
  .help:hover .q,
  .help:focus-within .q,
  .help.open .q {
    color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .q:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .pop {
    display: none;
    position: fixed;
    inset: auto;
    margin: 0;
    left: 0;
    top: 0;
    overflow: visible;
    /* Above dialogs and their backdrops. */
    z-index: 2000;
    box-sizing: border-box;
    width: 300px;
    max-width: calc(100vw - 16px);
    padding: 8px 10px;
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    box-shadow: var(--shadow-2);
    color: var(--text);
    font-size: var(--text-sm);
    font-weight: 400;
    line-height: 1.45;
    white-space: normal;
    text-align: left;
    letter-spacing: 0;
    text-transform: none;
  }
  /* Laid out but unseen while its size is measured. */
  .pop.measuring {
    display: block;
    visibility: hidden;
  }
  .pop.shown {
    display: block;
  }
  /* Keeps the bubble open while the pointer crosses the gap. */
  .pop::before {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    top: -8px;
    height: 8px;
  }
  .pop.above::before {
    top: auto;
    bottom: -8px;
  }
</style>
