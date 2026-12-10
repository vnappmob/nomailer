<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { focusOrigin } from "./focusOrigin";
  import Icon, { type IconName } from "./Icon.svelte";

  export interface MenuItem {
    label: string;
    /** Shortcut text shown at the right, e.g. "⌘R". */
    hint?: string;
    disabled?: boolean;
    /** Indent level, for a folder list. */
    depth?: number;
    /** A check item (categories): shown with a check mark when true. */
    checked?: boolean;
    /** With `checked`: one of a set of which one is chosen (a radio item). */
    radio?: boolean;
    /** Custom properties of a colour dot before the label (`--c`), for a category. */
    dot?: string;
    /** A command's icon before the label (commands moved into More, card ux-67). */
    icon?: IconName;
    /** A line above the item. */
    separator?: boolean;
    /** An item that deletes or removes something, in the danger colour (Remove… of an account). */
    danger?: boolean;
    /** Items of a submenu (card ux-94): the item opens it beside the menu instead of running `onselect`. */
    submenu?: MenuItem[];
    /** Text shown in the item's own style, for a menu of paragraph styles (card ux-94); a fixed class name. */
    preview?: string;
    /** A colour shown as a swatch; a submenu of swatches is drawn as a palette (Cell shading, card ux-97). */
    swatch?: string;
    /** A heading row ("4 messages", card ux-112): shown in small capitals, never selectable, skipped by the keys. */
    heading?: boolean;
    /** Quiet text after the label ("09:00" beside New event in Month, card ux-117). */
    note?: string;
    /** Tooltip of the row: the full reason a dimmed item cannot be used (card ux-120). */
    title?: string;
    onselect: () => void;
  }

  let {
    x,
    y,
    items,
    label,
    onclose,
    width,
    typeahead = false,
  }: {
    x: number;
    y: number;
    items: MenuItem[];
    label: string;
    onclose: () => void;
    /** A fixed width in px (the New menu, card ux-120); otherwise the menu fits its items. */
    width?: number;
    /** A letter moves to the next item that starts with it (the New menu, card ux-120). */
    typeahead?: boolean;
  } = $props();

  // Escape or Tab gives the focus back to the button that opened the menu.
  onDestroy(focusOrigin());
  /** When any item has an icon, the others keep the column. */
  const anyIcon = $derived(items.some((i) => i.icon !== undefined));
  /** In such a menu every row keeps the check column too, so all labels start at the same x. */
  const keepCheck = $derived(anyIcon && items.some((i) => i.checked !== undefined));
  let menu = $state<HTMLUListElement | null>(null);
  let left = $state(0);
  let top = $state(0);

  /** The index of the item whose submenu is open. */
  let openSub = $state<number | null>(null);
  let sub = $state<HTMLUListElement | null>(null);
  let subLeft = $state(0);
  let subTop = $state(0);

  function buttons(): HTMLButtonElement[] {
    return menu ? [...menu.querySelectorAll<HTMLButtonElement>(":scope > li > button:not(:disabled)")] : [];
  }

  /** The position in `items` of a top-level button (headings have none, so the DOM index is not it). */
  const indexOf = (button: Element | null): number => Number((button as HTMLElement | null)?.dataset.i ?? -1);

  let hoverTimer: ReturnType<typeof setTimeout> | undefined;
  /** How long the pointer rests on a row with a submenu before it opens (card ux-112). */
  const HOVER_OPEN_MS = 150;

  function subButtons(): HTMLButtonElement[] {
    return sub ? [...sub.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")] : [];
  }

  /** Opens the submenu of item `i` beside it: to the right when it fits, else to the left. */
  async function openSubmenu(i: number, from: HTMLElement, focusFirst: boolean) {
    if (openSub !== i) {
      openSub = i;
      await tick();
    }
    if (!sub || !menu) return;
    const row = from.getBoundingClientRect();
    const box = menu.getBoundingClientRect();
    const width = sub.offsetWidth;
    // Beside the menu, overlapping its edge by 4 px; to the left when there is no room on the right.
    subLeft = box.right + width - 4 <= window.innerWidth ? box.right - 4 : Math.max(0, box.left - width + 4);
    subTop = Math.max(0, Math.min(row.top - 5, window.innerHeight - sub.offsetHeight - 4));
    if (focusFirst) subButtons()[0]?.focus();
  }

  function closeSubmenu() {
    const i = openSub;
    openSub = null;
    if (i !== null) menu?.querySelector<HTMLButtonElement>(`:scope > li > button[data-i="${i}"]`)?.focus();
  }

  /** Keeps the menu inside the window, then focuses its first item. Runs again
   * when the items are replaced (the folder list of "Move to…"). */
  $effect(() => {
    void items;
    // Read now: once the owner closes the menu its props may no longer be
    // readable (the owner's state is null), and the tick below can resolve
    // after that.
    const at = { x, y };
    let live = true;
    void tick().then(() => {
      if (!live || !menu) return;
      left = Math.max(0, Math.min(at.x, window.innerWidth - menu.offsetWidth - 4));
      top = Math.max(0, Math.min(at.y, window.innerHeight - menu.offsetHeight - 4));
      buttons()[0]?.focus();
    });
    return () => {
      live = false;
    };
  });

  function keydown(e: KeyboardEvent) {
    const inSub = sub !== null && sub.contains(document.activeElement);
    if (inSub && (e.key === "Escape" || e.key === "ArrowLeft")) {
      e.preventDefault();
      e.stopPropagation();
      closeSubmenu();
      return;
    }
    const list = inSub ? subButtons() : buttons();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    if (!inSub && e.key === "ArrowRight") {
      const active = document.activeElement as HTMLButtonElement | null;
      const index = menu?.contains(active) ? indexOf(active) : -1;
      if (index >= 0 && items[index]?.submenu) {
        e.preventDefault();
        void openSubmenu(index, active as HTMLElement, true);
      }
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      onclose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      list[(i + 1) % list.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      list[(i - 1 + list.length) % list.length]?.focus();
    } else if (e.key === "Home") {
      e.preventDefault();
      list[0]?.focus();
    } else if (e.key === "End") {
      e.preventDefault();
      list[list.length - 1]?.focus();
    } else if (e.key === "Tab") {
      e.preventDefault();
      onclose();
    } else if (typeahead && !inSub && e.key.length === 1 && e.key.trim() !== "" && !e.metaKey && !e.ctrlKey && !e.altKey) {
      // Dimmed items have no button here, so they are skipped.
      const key = e.key.toLowerCase();
      const n = list.length;
      for (let step = 1; step <= n; step++) {
        const b = list[(i + step + n) % n];
        if (b && items[indexOf(b)]?.label.toLowerCase().startsWith(key)) {
          e.preventDefault();
          b.focus();
          break;
        }
      }
    }
  }

  onMount(() => {
    const away = (e: Event) => {
      if (!menu?.contains(e.target as Node)) onclose();
    };
    // Capture, so a click on something that stops propagation still closes the menu.
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("blur", onclose);
    window.addEventListener("resize", onclose);
    window.addEventListener("wheel", onclose, { passive: true, capture: true });
    return () => {
      clearTimeout(hoverTimer);
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("blur", onclose);
      window.removeEventListener("resize", onclose);
      window.removeEventListener("wheel", onclose, true);
    };
  });
</script>

<!-- The menu handles its own keys; the window handler of the app ignores keys while it is open. -->
<ul
  bind:this={menu}
  class="menu"
  role="menu"
  aria-label={label}
  style:left="{left}px"
  style:top="{top}px"
  style:width={width === undefined ? undefined : `${width}px`}
  style:box-sizing={width === undefined ? undefined : "border-box"}
  onkeydown={keydown}
  oncontextmenu={(e) => e.preventDefault()}
>
  <!-- Keyed by position: folder names repeat across subfolders, and the list is replaced as a whole. -->
  {#each items as item, i (i)}
    {#if item.separator}<li role="separator" class="sep"></li>{/if}
    {#if item.heading}
      <li role="presentation" class="heading">{item.label}</li>
    {:else}
    <li role="none" title={item.title}>
      <button
        data-i={i}
        role={item.checked === undefined ? "menuitem" : item.radio ? "menuitemradio" : "menuitemcheckbox"}
        aria-checked={item.checked}
        disabled={item.disabled}
        class:danger={item.danger}
        style:padding-left="{0.8 + (item.depth ?? 0) * 0.9}rem"
        aria-haspopup={item.submenu ? "menu" : undefined}
        aria-expanded={item.submenu ? openSub === i : undefined}
        class:open={item.submenu !== undefined && openSub === i}
        onclick={(e) => (item.submenu ? void openSubmenu(i, e.currentTarget, true) : item.onselect())}
        onmouseenter={(e) => {
          // The keys go on from the item under the pointer, and only one row is lit.
          const row = e.currentTarget;
          if (!item.disabled) row.focus();
          clearTimeout(hoverTimer);
          if (item.submenu && !item.disabled) {
            // The row that is already open stays; another opens once the pointer rests on it.
            if (openSub === i) return;
            hoverTimer = setTimeout(() => void openSubmenu(i, row, false), openSub === null ? HOVER_OPEN_MS : 0);
          } else if (openSub !== null) openSub = null;
        }}
      >
        <span class="text"
          >{#if item.checked !== undefined || keepCheck}<span class="check" aria-hidden="true">{item.checked ? "✓" : ""}</span>{/if}{#if anyIcon}<span class="glyph" aria-hidden="true">{#if item.icon}<Icon name={item.icon} size={16} />{/if}</span>{/if}{#if item.dot}<span
              class="dot"
              style={item.dot}
              aria-hidden="true"
            ></span>{/if}{item.label}</span
        >
        {#if item.note}<span class="note">{item.note}</span>{/if}
        {#if item.hint}<span class="hint">{item.hint}</span>{/if}
        {#if item.submenu}<span class="more" aria-hidden="true"><Icon name="chevronRight" size={12} /></span>{/if}
      </button>
      {#if item.submenu && openSub === i}
        {@const palette = item.submenu.some((c) => c.swatch !== undefined)}
        <ul bind:this={sub} class="menu sub" class:palette role="menu" aria-label={item.label} style:left="{subLeft}px" style:top="{subTop}px">
          {#if palette}<li role="none" class="palette-head"><span aria-hidden="true">Theme colours</span></li>{/if}
          {#each item.submenu as child, k (k)}
            {#if child.separator}<li role="separator" class="sep"></li>{/if}
            <li role="none" class:swatch-cell={child.swatch !== undefined}>
              {#if child.swatch !== undefined}
                <button
                  class="swatch"
                  class:current={child.checked}
                  role="menuitemradio"
                  aria-checked={child.checked ?? false}
                  aria-label={child.label}
                  title={child.label}
                  style:--c={child.swatch}
                  onclick={child.onselect}
                  onmouseenter={(e) => e.currentTarget.focus()}
                ></button>
              {:else}
              <button
                role={child.checked === undefined ? "menuitem" : child.radio ? "menuitemradio" : "menuitemcheckbox"}
                aria-checked={child.checked}
                disabled={child.disabled}
                onclick={child.onselect}
                onmouseenter={(e) => {
                  if (!child.disabled) e.currentTarget.focus();
                }}
              >
                <span class="text"
                  >{#if child.checked !== undefined}<span class="check" aria-hidden="true">{child.checked ? "✓" : ""}</span>{/if}{#if child.preview}<span
                      class="preview {child.preview}">{child.label}</span
                    >{:else}{child.label}{/if}</span
                >
                {#if child.hint}<span class="hint">{child.hint}</span>{/if}
              </button>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </li>
    {/if}
  {/each}
</ul>

<style>
  .menu {
    position: fixed;
    z-index: 30;
    min-width: 13rem;
    max-height: calc(100vh - 1rem);
    overflow-y: auto;
    margin: 0;
    padding: var(--space-2);
    list-style: none;
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    font-size: var(--text-md);
  }
  button {
    display: flex;
    width: 100%;
    justify-content: space-between;
    gap: var(--space-6);
    min-height: 28px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    padding: 0 var(--space-4);
    text-align: left;
  }
  /* The highlighted item is the one under the pointer, or the focused one while
     the keys are used (`:focus-visible`). The menu focuses its first item when
     it opens, but after a click or a right-click that focus is not visible, so
     a menu opened with the pointer shows no highlighted item (macOS, Outlook). */
  button:focus {
    outline: none;
  }
  button:focus-visible,
  button:hover:not(:disabled) {
    background: var(--accent);
    color: var(--accent-text);
  }
  button:focus-visible .hint,
  button:hover:not(:disabled) .hint {
    color: inherit;
  }
  button:disabled {
    color: var(--text-disabled);
  }
  button.danger:not(:disabled) {
    color: var(--danger);
  }
  button.danger:focus-visible,
  button.danger:hover:not(:disabled) {
    background: var(--danger);
    color: #ffffff;
  }
  .hint {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .note {
    margin-left: auto;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  button:focus-visible .note,
  button:hover:not(:disabled) .note {
    color: inherit;
  }
  button:disabled .note {
    color: var(--text-disabled);
  }
  .text {
    display: inline-flex;
    align-items: center;
    gap: var(--space-3);
  }
  .check {
    display: inline-block;
    width: 1em;
    text-align: center;
  }
  .glyph {
    display: inline-flex;
    width: 16px;
    height: 16px;
    flex-shrink: 0;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--c);
    flex-shrink: 0;
  }
  .more {
    display: inline-flex;
    margin-left: auto;
    color: var(--text-tertiary);
  }
  button.open:not(:focus-visible):not(:hover) {
    background: var(--surface-selected);
  }
  .sub {
    min-width: 11rem;
  }
  /* Paragraph styles shown in their own style (Styles ›, card ux-94). */
  .preview.h1 {
    font-size: 19px;
    font-weight: 700;
  }
  .preview.h2 {
    font-size: 16px;
    font-weight: 700;
  }
  .preview.h3 {
    font-size: 14px;
    font-weight: 700;
  }
  .preview.quote {
    border-left: 3px solid var(--line-strong);
    padding-left: var(--space-3);
    font-style: italic;
  }
  /* Cell shading (card ux-97): ten swatches a row, then No colour. */
  .palette {
    display: grid;
    grid-template-columns: repeat(10, 18px);
    gap: 3px;
    width: auto;
    min-width: 0;
  }
  .palette > li:not(.swatch-cell) {
    grid-column: 1 / -1;
  }
  .palette-head {
    padding: var(--space-1) 2px var(--space-2);
    font-size: 10px;
    font-weight: 650;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-tertiary);
  }
  button.swatch {
    width: 18px;
    min-height: 18px;
    height: 18px;
    padding: 0;
    border-radius: 3px;
    border: 1px solid color-mix(in srgb, var(--text) 18%, transparent);
    background: var(--c);
  }
  button.swatch:focus-visible,
  button.swatch:hover,
  button.swatch.current {
    background: var(--c);
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .heading {
    padding: var(--space-3) var(--space-4) var(--space-2);
    font-size: 10px;
    font-weight: 650;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-tertiary);
    user-select: none;
  }
  .sep {
    height: 1px;
    margin: var(--space-2) 0;
    background: var(--line);
  }
</style>
