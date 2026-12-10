<script lang="ts" module>
  import type { IconName } from "./Icon.svelte";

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
    /** `hidden` is given to More: the commands that did not fit, in bar order (card ux-67). */
    run: (anchor: HTMLElement, hidden?: Command[]) => void;
  }
</script>

<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import { rovingToolbar } from "./roving";
  import { hiddenFor, type BarModel } from "./commandFit";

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
    const resized = new ResizeObserver(fit);
    if (bar) resized.observe(bar);
    // Density and the Ribbon or Simplified form change the size of every button.
    const changed = new MutationObserver(fit);
    changed.observe(document.documentElement, { attributes: true, attributeFilter: ["data-density", "data-command-bar"] });
    fit();
    return () => {
      resized.disconnect();
      changed.disconnect();
    };
  });

  // Labels, the selection and the busy state change the buttons' widths.
  $effect(() => {
    void [primary, sync, groups, trailing];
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
  ><span class="glyph" class:turning={c.busy}><Icon name={c.icon} /></span><span class="text">{c.label}</span>{#if c.id === "more" && hidden.size > 0}<span class="count" aria-hidden="true">{hidden.size}</span>{/if}</button>
{/snippet}

<div class="bar" role="toolbar" aria-label={label} aria-orientation="horizontal" use:rovingToolbar bind:this={bar}>
  {@render button(primary, "primary new")}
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
