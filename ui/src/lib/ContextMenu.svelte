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
    onselect: () => void;
  }

  let {
    x,
    y,
    items,
    label,
    onclose,
  }: {
    x: number;
    y: number;
    items: MenuItem[];
    label: string;
    onclose: () => void;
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

  function buttons(): HTMLButtonElement[] {
    return menu ? [...menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")] : [];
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
    const list = buttons();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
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
  onkeydown={keydown}
  oncontextmenu={(e) => e.preventDefault()}
>
  <!-- Keyed by position: folder names repeat across subfolders, and the list is replaced as a whole. -->
  {#each items as item, i (i)}
    {#if item.separator}<li role="separator" class="sep"></li>{/if}
    <li role="none">
      <button
        role={item.checked === undefined ? "menuitem" : item.radio ? "menuitemradio" : "menuitemcheckbox"}
        aria-checked={item.checked}
        disabled={item.disabled}
        class:danger={item.danger}
        style:padding-left="{0.8 + (item.depth ?? 0) * 0.9}rem"
        onclick={item.onselect}
        onmouseenter={(e) => {
          // The keys go on from the item under the pointer, and only one row is lit.
          if (!item.disabled) e.currentTarget.focus();
        }}
      >
        <span class="text"
          >{#if item.checked !== undefined || keepCheck}<span class="check" aria-hidden="true">{item.checked ? "✓" : ""}</span>{/if}{#if anyIcon}<span class="glyph" aria-hidden="true">{#if item.icon}<Icon name={item.icon} size={16} />{/if}</span>{/if}{#if item.dot}<span
              class="dot"
              style={item.dot}
              aria-hidden="true"
            ></span>{/if}{item.label}</span
        >
        {#if item.hint}<span class="hint">{item.hint}</span>{/if}
      </button>
    </li>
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
  .sep {
    height: 1px;
    margin: var(--space-2) 0;
    background: var(--line);
  }
</style>
