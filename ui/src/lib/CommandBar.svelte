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
    run: (anchor: HTMLElement) => void;
  }
</script>

<script lang="ts">
  import Icon from "./Icon.svelte";
  import { rovingToolbar } from "./roving";

  /**
   * The command bar under the title bar (D28): the primary command first,
   * then groups separated by a line, and trailing commands at the far end.
   * Ribbon (icon over label) or simplified (icon beside label) follows
   * `data-command-bar` on the root element; see docs/06-design-system.md.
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
</script>

{#snippet button(c: Command, cls: string)}
  <button
    class={cls}
    class:danger={c.danger}
    title={c.title}
    disabled={c.disabled}
    aria-pressed={c.pressed}
    aria-busy={c.busy}
    onclick={(e) => c.run(e.currentTarget)}
  ><span class="glyph" class:turning={c.busy}><Icon name={c.icon} /></span><span class="text">{c.label}</span></button>
{/snippet}

<div class="bar" role="toolbar" aria-label={label} aria-orientation="horizontal" use:rovingToolbar>
  {@render button(primary, "primary new")}
  {#if sync}
    {@render button(sync, "quiet cmd sync")}
  {/if}
  <!-- Groups that do not fit are clipped at the right; trailing commands such as More stay visible. -->
  <div class="groups">
    {#each groups as group, i (i)}
      <span class="sep" aria-hidden="true"></span>
      {#each group as c (c.id)}
        {@render button(c, "quiet cmd")}
      {/each}
    {/each}
  </div>
  {#each trailing as c (c.id)}
    {@render button(c, "quiet cmd")}
  {/each}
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
  .new {
    flex-shrink: 0;
    padding: 0 var(--space-5);
    min-height: 36px;
    gap: var(--space-3);
  }
  .sep {
    flex-shrink: 0;
    width: 1px;
    height: 36px;
    margin: 0 var(--space-3);
    background: var(--line);
  }
  .groups {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    /* Room for the focus ring, which the clipping would cut off. */
    padding: var(--space-2) var(--space-2) var(--space-2) 0;
    overflow: hidden;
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
  }
  :global(:root[data-command-bar="simplified"]) .sep {
    height: 22px;
  }
</style>
