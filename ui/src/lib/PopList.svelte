<script lang="ts" module>
  export interface PopItem {
    /** What `onselect` gets back. */
    value: string;
    label: string;
    /** A small line after the label: why this row is chosen, or what it is. */
    note?: string | null;
    /** A small line under the label, for a choice the label does not explain. */
    detail?: string;
    /** Custom properties of a colour swatch before the label (`--c`). */
    swatch?: string;
    /** Shown dimmed and not chosen: kept so the user sees why it is not on offer. */
    disabled?: boolean;
  }
  export interface PopGroup {
    heading?: string;
    /** A line above the group. */
    rule?: boolean;
    items: PopItem[];
  }
</script>

<script lang="ts">
  import { onMount, tick } from "svelte";

  /**
   * A list that opens from a button and floats at the top layer of the window
   * (design system, "Dropdowns in dialogs and sheets"). It is moved under
   * `<body>`, so no box with `overflow` or a transform around the button
   * (a dialog, a sheet) can cut it or fix its position. Its right edge is the
   * button's, 4 px below or above it, whichever has the room; a long list
   * scrolls. Escape closes only the list; so does a click outside it.
   */
  let {
    anchor,
    groups,
    selected = null,
    footer = null,
    label,
    onselect,
    onclose,
  }: {
    /** The button that opened the list. */
    anchor: HTMLElement;
    groups: PopGroup[];
    /** The `value` that carries the check mark. */
    selected?: string | null;
    /** A last row after a line, e.g. "Choose where new events go…". */
    footer?: { label: string; onselect: () => void } | null;
    label: string;
    onselect: (value: string) => void;
    onclose: () => void;
  } = $props();

  const GAP = 4;
  const EDGE = 8;
  let box = $state<HTMLDivElement | null>(null);
  // No height limit before the first measure: a list cut to no height would
  // carry a scroll bar, and a scroll bar that takes room (a mouse without a
  // trackpad, or "Always" in macOS settings) would widen it while measured.
  let place = $state<{
    right: number;
    top: number | null;
    bottom: number | null;
    maxHeight: number | null;
    maxWidth: number | null;
    minWidth: number;
  }>({
    right: 0,
    top: 0,
    bottom: null,
    maxHeight: null,
    maxWidth: null,
    minWidth: 0,
  });
  let measured = $state(false);

  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return { destroy: () => node.remove() };
  }

  function buttons(): HTMLButtonElement[] {
    return box ? [...box.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")] : [];
  }

  /** Puts the list under or over the button from the room each side has. */
  function position() {
    if (!box) return;
    const r = anchor.getBoundingClientRect();
    const below = window.innerHeight - r.bottom - GAP - EDGE;
    const above = r.top - GAP - EDGE;
    // Measure at natural height: the scroll limit is applied afterwards.
    const wanted = box.scrollHeight + 2;
    const down = wanted <= below || below >= above;
    const room = Math.max(96, down ? below : above);
    // The list is placed by its right edge, so that a width that changes
    // after this measure (a scroll bar that takes room appears once the
    // height is limited) moves its left edge, never the edge on the button.
    const viewport = document.documentElement.clientWidth;
    const width = box.offsetWidth;
    const edge = Math.max(EDGE + width, Math.min(r.right, viewport - EDGE));
    place = {
      right: viewport - edge,
      top: down ? r.bottom + GAP : null,
      bottom: down ? null : window.innerHeight - r.top + GAP,
      maxHeight: room,
      maxWidth: viewport - 2 * EDGE,
      minWidth: r.width,
    };
  }

  onMount(() => {
    void tick().then(() => {
      position();
      measured = true;
      const on = box?.querySelector<HTMLButtonElement>('button[aria-checked="true"]:not(:disabled)');
      (on ?? buttons()[0])?.focus();
      on?.scrollIntoView({ block: "nearest" });
    });
    const away = (e: Event) => {
      const t = e.target as Node;
      if (!box?.contains(t) && !anchor.contains(t)) onclose();
    };
    // Escape closes this list and nothing under it (the dialog it was opened from).
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      onclose();
    };
    const resize = () => onclose();
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", esc, true);
    window.addEventListener("resize", resize);
    window.addEventListener("blur", resize);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", esc, true);
      window.removeEventListener("resize", resize);
      window.removeEventListener("blur", resize);
      // The focus goes back to the button, unless a click already put it elsewhere.
      if (document.activeElement === document.body || box?.contains(document.activeElement)) anchor.focus();
    };
  });

  function keydown(e: KeyboardEvent) {
    const list = buttons();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    const go = (n: number) => {
      e.preventDefault();
      e.stopPropagation();
      list[(n + list.length) % list.length]?.focus();
    };
    if (e.key === "ArrowDown") go(i + 1);
    else if (e.key === "ArrowUp") go(i - 1);
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(list.length - 1);
    else if (e.key === "Tab") {
      e.preventDefault();
      onclose();
    }
  }
</script>

<div
  use:portal
  bind:this={box}
  class="pop"
  class:measured
  role="listbox"
  aria-label={label}
  tabindex="-1"
  style:right="{place.right}px"
  style:top={place.top === null ? undefined : `${place.top}px`}
  style:bottom={place.bottom === null ? undefined : `${place.bottom}px`}
  style:max-height={place.maxHeight === null ? undefined : `${place.maxHeight}px`}
  style:max-width={place.maxWidth === null ? undefined : `${place.maxWidth}px`}
  style:min-width="{place.minWidth}px"
  onkeydown={keydown}
>
  {#each groups as g, gi (gi)}
    {#if g.rule}<hr />{/if}
    {#if g.heading}<div class="heading" role="presentation">{g.heading}</div>{/if}
    {#each g.items as item (item.value)}
      <button
        type="button"
        role="option"
        aria-selected={selected === item.value}
        aria-checked={selected === item.value}
        aria-disabled={item.disabled ? "true" : undefined}
        disabled={item.disabled}
        class:off={item.disabled}
        onclick={() => onselect(item.value)}
        onmouseenter={(e) => {
          if (!item.disabled) e.currentTarget.focus();
        }}
      >
        <span class="check" aria-hidden="true">{selected === item.value ? "✓" : ""}</span>
        {#if item.swatch}<span class="swatch" style={item.swatch} aria-hidden="true"></span>{/if}
        <span class="name">{item.label}{#if item.detail}<span class="detail">{item.detail}</span>{/if}</span>
        {#if item.note}<small>{item.note}</small>{/if}
      </button>
    {/each}
  {/each}
  {#if footer}
    <hr />
    <button type="button" class="footer" role="option" aria-selected="false" onclick={footer.onselect}>
      <span class="check" aria-hidden="true"></span><span class="name">{footer.label}</span>
    </button>
  {/if}
</div>

<style>
  .pop {
    position: fixed;
    z-index: 100;
    box-sizing: border-box;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: var(--space-2);
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    font-size: var(--text-md);
    /* Hidden until measured, so the first frame does not flash at the wrong place. */
    visibility: hidden;
  }
  .pop.measured {
    visibility: visible;
  }
  .pop:focus {
    outline: none;
  }
  .heading {
    padding: var(--space-3) var(--space-4) var(--space-1);
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  button {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    min-height: 28px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    padding: 0 var(--space-4);
    text-align: left;
    color: inherit;
  }
  button:focus {
    outline: none;
  }
  button:focus-visible,
  button:hover:not(:disabled) {
    background: var(--accent);
    color: var(--accent-text);
  }
  button:focus-visible small,
  button:hover:not(:disabled) small {
    color: inherit;
  }
  button.off {
    color: var(--text-disabled);
    opacity: 0.7;
  }
  .check {
    display: inline-block;
    width: 1em;
    text-align: center;
    flex-shrink: 0;
  }
  .swatch {
    width: 10px;
    height: 10px;
    border-radius: 3px;
    background: var(--c);
    flex-shrink: 0;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail {
    display: block;
    padding-bottom: var(--space-2);
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  button:has(.detail) {
    align-items: start;
    padding-top: var(--space-2);
  }
  button:focus-visible .detail,
  button:hover:not(:disabled) .detail {
    color: inherit;
  }
  small {
    margin-left: var(--space-6);
    font-size: var(--text-sm);
    color: var(--text-tertiary);
    white-space: nowrap;
  }
  .footer {
    color: var(--text-secondary);
  }
  hr {
    border: 0;
    height: 1px;
    margin: var(--space-2) 0;
    background: var(--line);
  }
</style>
