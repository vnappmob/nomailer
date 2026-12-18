<script lang="ts" module>
  import type { IconName } from "./Icon.svelte";
  import type { MenuItem } from "./ContextMenu.svelte";

  /** The menu of the split arrow on the primary command (card ux-120). */
  export interface SplitMenu {
    /** The menu's accessible name ("New items"). */
    label: string;
    /** Built when the menu opens. */
    items: () => MenuItem[] | Promise<MenuItem[]>;
    /** Every item is dimmed: the arrow is too. */
    disabled?: boolean;
  }

  /** One command of the bar; `anchor` is the button, for commands that open a menu under it. */
  export interface Command {
    id: string;
    label: string;
    icon: IconName;
    /** Tooltip, with the shortcut. */
    title: string;
    disabled?: boolean;
    pressed?: boolean;
    /** The command is running: its icon turns (Sync). */
    busy?: boolean;
    danger?: boolean;
    /** The shortcut, for the command's line in More's menu when the bar has no room for it. */
    hint?: string;
    /** More only: shown only while commands are hidden in it (a bar that has no menu of its own). */
    overflowOnly?: boolean;
    /** Trailing only: stays in the bar when it is cut (My Day, card ux-118). */
    keep?: boolean;
    /** A peek of what the command shows (My Day, card ux-128): the pointer resting on the button, and right-click, Shift+F10 or the Menu key on it. */
    peek?: { enter: () => void; leave: () => void; open: () => void };
    /** Primary only: a split arrow beside the button that opens this menu (card ux-120); it never goes into More. */
    menu?: SplitMenu;
    /** `hidden` is given to More: the commands that did not fit, in bar order (card ux-67). */
    run: (anchor: HTMLElement, hidden?: Command[]) => void;
  }
</script>

<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import { rovingToolbar } from "./roving";
  import { commandShape, hiddenFor, type BarModel } from "./commandFit";

  /**
   * The command bar under the title bar (D28): the primary command first,
   * then groups separated by a line, and trailing commands flush with the
 * right edge (card ux-119).
   * Ribbon (icon over label) or simplified (icon beside label) follows
   * `data-command-bar` on the root element; see docs/06-design-system.md.
   * The bar never scrolls or clips a button: commands that do not fit go into
   * More, from the right end, one at a time (card ux-67, `commandFit.ts`).
   */
  let {
    primary,
    sync,
    groups,
    trailing,
    label,
  }: {
    primary: Command;
    /** Sync, right after the primary command: an ordinary command button (card ux-66). */
    sync?: Command;
    groups: Command[][];
    trailing: Command[];
    label: string;
  } = $props();

  let bar = $state<HTMLElement | null>(null);

  /** The split arrow's open menu, placed under the primary button (card ux-120). */
  let splitMenu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let arrow = $state<HTMLButtonElement | null>(null);
  /** The pointer went down on the arrow while its menu was open: that press closes it, the click must not open it again. */
  let pressedOpen = false;
  /** The menu is 292 px wide: room for the short reason of a dimmed item (#mail-newmenu-spec). */
  const SPLIT_MENU_WIDTH = 292;

  async function openSplit() {
    const m = primary.menu;
    if (!m || !arrow || m.disabled) return;
    const built = await m.items();
    const box = (arrow.parentElement ?? arrow).getBoundingClientRect();
    splitMenu = {
      x: box.left,
      y: box.bottom + 4,
      // The menu closes before the item runs.
      items: built.map((it) => ({
        ...it,
        onselect: () => {
          splitMenu = null;
          it.onselect();
        },
      })),
    };
  }

  function arrowClick() {
    if (pressedOpen || splitMenu) {
      pressedOpen = false;
      splitMenu = null;
      return;
    }
    void openSplit();
  }

  function arrowKey(e: KeyboardEvent) {
    // Down opens the menu as Enter and Space do; it must not reach the window's next-message key.
    if (e.key === "ArrowDown" && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) {
      e.preventDefault();
      e.stopPropagation();
      if (!splitMenu) void openSplit();
    }
  }
  /** Ids of the commands that did not fit, hidden from the bar and listed first in More's menu. */
  let hidden = $state<ReadonlySet<string>>(new Set());

  const more = $derived(trailing.find((c) => c.id === "more"));
  const others = $derived(trailing.filter((c) => c.id !== "more"));
  /** In bar order: Sync, the groups, the trailing commands. */
  const inBarOrder = $derived([...(sync ? [sync] : []), ...groups.flat(), ...others]);
  const hiddenCommands = $derived(inBarOrder.filter((c) => hidden.has(c.id)));
  /**
   * The first trailing command still in the bar: its automatic left margin is
   * the flexible space of the approved screens (`<span class="fill">`, card
   * ux-119), which pushes the trailing group to the right edge and is zero
   * when the bar is full, so the fit below never counts it.
   */
  const endId = $derived(others.find((c) => !hidden.has(c.id))?.id ?? more?.id);

  /** Measures every command in place, then hides the ones that do not fit. */
  function fit() {
    if (!bar) return;
    // Everything is shown while it is measured; the same task puts the classes back, before any paint.
    const cut = [...bar.querySelectorAll<HTMLElement>(".cut")];
    for (const e of cut) e.classList.remove("cut");
    // With its margins: the primary button keeps room after it. The automatic left margin of
    // the first trailing command is free space, not width, so it is left out.
    const width = (id: string) => {
      const el = bar!.querySelector<HTMLElement>(`[data-command="${CSS.escape(id)}"]`);
      if (!el) return 0;
      const m = getComputedStyle(el);
      const left = el.classList.contains("end") ? 0 : parseFloat(m.marginLeft);
      return el.getBoundingClientRect().width + left + parseFloat(m.marginRight);
    };
    const style = getComputedStyle(bar);
    const sepEl = bar.querySelector<HTMLElement>(".sep");
    const sepStyle = sepEl ? getComputedStyle(sepEl) : null;
    const model: BarModel = {
      available: bar.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight),
      gap: parseFloat(style.columnGap) || 0,
      sep: sepEl && sepStyle ? sepEl.getBoundingClientRect().width + parseFloat(sepStyle.marginLeft) + parseFloat(sepStyle.marginRight) : 0,
      primary: width(primary.id),
      more: more ? width(more.id) : 0,
      moreAlways: more !== undefined && more.overflowOnly !== true,
      sync: sync ? { id: sync.id, width: width(sync.id) } : undefined,
      groups: groups.map((g) => g.map((c) => ({ id: c.id, width: width(c.id) }))),
      trailing: others.map((c) => ({ id: c.id, width: width(c.id), keep: c.keep })),
    };
    const next = hiddenFor(model);
    for (const e of cut) e.classList.add("cut");
    if (next.size !== hidden.size || [...next].some((id) => !hidden.has(id))) hidden = next;
  }

  onMount(() => {
    // Registered before the menu's own capture listener, so it runs first and sees the menu still open.
    const press = (e: PointerEvent) => {
      pressedOpen = splitMenu !== null && arrow !== null && arrow.contains(e.target as Node);
    };
    window.addEventListener("pointerdown", press, true);
    const resized = new ResizeObserver(fit);
    if (bar) resized.observe(bar);
    // Density and the Ribbon or Simplified form change the size of every button.
    const changed = new MutationObserver(fit);
    changed.observe(document.documentElement, { attributes: true, attributeFilter: ["data-density", "data-command-bar"] });
    fit();
    return () => {
      window.removeEventListener("pointerdown", press, true);
      resized.disconnect();
      changed.disconnect();
    };
  });

  // Labels, the selection and the busy state change the buttons' widths.
  // Only a change of what the buttons say or whether they are enabled can change their widths; a
  // rebuilt list of the same commands (an outbox read again, a poll) measures nothing (card perf-09).
  let fitted = "";
  $effect(() => {
    const shape = commandShape([primary, sync, ...groups.flat(), ...trailing]);
    if (shape === fitted) return;
    fitted = shape;
    queueMicrotask(fit);
  });
</script>

{#snippet button(c: Command, cls: string)}
  <button
    class={cls}
    class:danger={c.danger}
    class:end={c.id === endId}
    class:cut={c.overflowOnly ? hidden.size === 0 : hidden.has(c.id)}
    data-command={c.id}
    title={c.id === "more" && hidden.size > 0 ? `More commands (${hidden.size} hidden)` : c.title}
    disabled={c.disabled}
    aria-pressed={c.pressed}
    aria-busy={c.busy}
    onclick={(e) => c.run(e.currentTarget, c.id === "more" ? hiddenCommands : undefined)}
    onpointerenter={c.peek ? () => c.peek?.enter() : undefined}
    onpointerleave={c.peek ? () => c.peek?.leave() : undefined}
    oncontextmenu={c.peek
      ? (e) => {
          e.preventDefault();
          c.peek?.open();
        }
      : undefined}
    onkeydown={c.peek
      ? (e) => {
          if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
            e.preventDefault();
            // The window's handler would open the message menu for the same key.
            e.stopPropagation();
            c.peek?.open();
          }
        }
      : undefined}
  ><span class="glyph" class:turning={c.busy}><Icon name={c.icon} /></span><span class="text">{c.label}</span>{#if c.id === "more" && hidden.size > 0}<span class="count" aria-hidden="true">{hidden.size}</span>{/if}</button>
{/snippet}

<div class="bar" role="toolbar" aria-label={label} aria-orientation="horizontal" use:rovingToolbar bind:this={bar}>
  {#if primary.menu}
    <!-- One command for the fit: the arrow belongs to the button and never goes into More (card ux-120). -->
    <span class="split" data-command={primary.id}>
      <button class="primary new main" title={primary.title} disabled={primary.disabled} onclick={(e) => primary.run(e.currentTarget)}
        ><span class="glyph"><Icon name={primary.icon} /></span><span class="text">{primary.label}</span></button
      ><button
        bind:this={arrow}
        class="primary arrow"
        aria-label="More new items"
        title="More new items"
        aria-haspopup="menu"
        aria-expanded={splitMenu !== null}
        disabled={primary.menu.disabled}
        onclick={arrowClick}
        onkeydown={arrowKey}><Icon name="chevronDown" size={14} /></button
      >
    </span>
  {:else}
    {@render button(primary, "primary new")}
  {/if}
  {#if sync}
    {@render button(sync, "quiet cmd sync")}
  {/if}
  {#each groups as group, i (i)}
    <span class="sep" class:cut={group.every((c) => hidden.has(c.id))} aria-hidden="true"></span>
    {#each group as c (c.id)}
      {@render button(c, "quiet cmd")}
    {/each}
  {/each}
  {#each others as c (c.id)}
    {@render button(c, "quiet cmd")}
  {/each}
  {#if more}
    {@render button(more, "quiet cmd more")}
  {/if}
</div>
{#if splitMenu && primary.menu}
  <!-- Outside the toolbar, so its items are not part of the bar's arrow-key ring; its keys stay with it. -->
  <div class="split-menu" role="presentation" onkeydown={(e) => e.stopPropagation()}>
    <ContextMenu x={splitMenu.x} y={splitMenu.y} items={splitMenu.items} label={primary.menu.label} width={SPLIT_MENU_WIDTH} typeahead onclose={() => (splitMenu = null)} />
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    /* Same height in every module: the module below it never squeezes it (ux-09). */
    flex-shrink: 0;
    height: var(--commandbar-h);
    box-sizing: border-box;
    padding: 0 var(--space-4);
    overflow: hidden;
    background: var(--surface);
    border-bottom: 1px solid var(--line);
  }
  /* Ribbon: 40 px high, 14 px label, 18 px icon (card ux-67, mockup "mail-newmsg-b"), centred on the bar; Simplified keeps the control height. */
  .new {
    flex-shrink: 0;
    min-height: 40px;
    margin-right: var(--space-3);
    padding: 0 var(--space-5) 0 14px;
    gap: var(--space-3);
    font-size: var(--text-base);
  }
  .new :global(.icon) {
    width: 18px;
    height: 18px;
  }
  /* The split button (card ux-120, #mail-newmsg-b): the main part and a 30 px arrow, one command for the fit. */
  .split {
    display: inline-flex;
    flex-shrink: 0;
    margin-right: var(--space-3);
  }
  .split > .main {
    margin-right: 0;
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }
  .split > .arrow {
    flex-shrink: 0;
    width: 30px;
    min-width: 0;
    min-height: 40px;
    padding: 0;
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
    border-left: 1px solid color-mix(in srgb, var(--accent-text) 30%, transparent);
  }
  .split > .arrow[aria-expanded="true"]:not(:disabled) {
    background: var(--accent-hover);
    border-color: var(--accent-hover);
    border-left-color: color-mix(in srgb, var(--accent-text) 30%, transparent);
  }
  .split > .arrow:disabled {
    border-left-color: var(--line);
  }
  .split-menu {
    display: contents;
  }
  .sep {
    flex-shrink: 0;
    width: 1px;
    height: 36px;
    margin: 0 var(--space-3);
    background: var(--line);
  }
  /* A command that does not fit moves into More; it keeps its place in the order, so it comes back as the window widens. */
  .cut {
    display: none !important;
  }
  /* The flexible space before the trailing group (card ux-119). */
  .end {
    margin-left: auto;
  }
  .more {
    position: relative;
  }
  .count {
    position: absolute;
    top: 4px;
    right: 6px;
    min-width: 14px;
    height: 14px;
    padding: 0 3px;
    box-sizing: border-box;
    border-radius: 7px;
    background: var(--surface-selected);
    color: var(--text-secondary);
    font-size: 10px;
    font-weight: var(--weight-strong);
    line-height: 14px;
    text-align: center;
  }
  /* Ribbon: icon (18 px) over a label in --text-xs, at least 52 px wide. */
  .cmd {
    flex-direction: column;
    gap: var(--space-1);
    flex-shrink: 0;
    min-width: 52px;
    min-height: 50px;
    padding: var(--space-2) var(--space-3);
    font-size: var(--text-xs);
  }
  .cmd :global(.icon) {
    width: 18px;
    height: 18px;
  }
  .glyph {
    display: inline-flex;
  }
  .turning {
    animation: turn 1.1s linear infinite;
  }
  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .turning {
      animation: none;
    }
  }
  .cmd[aria-pressed="true"] {
    background: var(--surface-selected);
    color: var(--text);
  }
  /* Sync never has a background, while syncing or on hover, so it cannot look taller than New message; the turning icon and "Syncing…" show the state. */
  .cmd.sync,
  .cmd.sync:hover,
  .cmd.sync:hover:not(:disabled),
  .cmd.sync[aria-pressed="true"],
  .cmd.sync[aria-pressed="true"]:hover {
    background: transparent;
    box-shadow: none;
  }
  .cmd.danger:not(:disabled) :global(.icon) {
    color: var(--danger);
  }
  /* Simplified: one row, icon (16 px) beside a label in --text-md. */
  :global(:root[data-command-bar="simplified"]) .cmd {
    flex-direction: row;
    gap: var(--space-2);
    min-width: 0;
    min-height: var(--control-h);
    padding: 0 var(--space-3);
    font-size: var(--text-md);
  }
  :global(:root[data-command-bar="simplified"]) .cmd :global(.icon) {
    width: 16px;
    height: 16px;
  }
  :global(:root[data-command-bar="simplified"]) .new {
    min-height: var(--control-h);
    margin-right: 0;
    padding: 0 var(--space-5);
    font-size: var(--text-md);
  }
  :global(:root[data-command-bar="simplified"]) .split {
    margin-right: 0;
  }
  :global(:root[data-command-bar="simplified"]) .split > .arrow {
    width: 24px;
    min-height: var(--control-h);
  }
  :global(:root[data-command-bar="simplified"]) .new :global(.icon) {
    width: 16px;
    height: 16px;
  }
  :global(:root[data-command-bar="simplified"]) .count {
    top: 2px;
    right: 2px;
  }
  :global(:root[data-command-bar="simplified"]) .sep {
    height: 22px;
  }
</style>
