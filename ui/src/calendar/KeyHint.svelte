<script lang="ts">
  import { IS_MAC } from "../lib/shortcuts";
  import type { KeyMode } from "./directKeys";

  /**
   * The small bar at the foot of a calendar view while an event is being moved
   * with the keys (card ux-114, slice 3, "Bàn phím · dời và đổi độ dài"): what
   * is moving and which keys do what. It disappears when the change is saved or
   * put back.
   */
  let { title, mode }: { title: string; mode: KeyMode } = $props();

  const alt = IS_MAC ? "⌥" : "Alt+";
  const mod = IS_MAC ? "⌘⌥" : "Ctrl+Alt+";
  const shift = IS_MAC ? "⇧⌥" : "Shift+Alt+";

  const groups = $derived.by((): { keys: string[]; what: string }[] => {
    const day = { keys: [`${mod}←`, `${mod}→`], what: "day" };
    if (mode === "timed") return [{ keys: [`${alt}↑`, `${alt}↓`], what: "15 min" }, day, { keys: [`${shift}↑`, `${shift}↓`], what: "length" }];
    if (mode === "month") return [{ keys: [`${alt}↑`, `${alt}↓`], what: "week" }, day];
    return [day, { keys: [`${shift}←`, `${shift}→`], what: "length" }];
  });
</script>

<div class="kbar" data-key-hint>
  <b>Moving “{title || "(No title)"}”</b>
  {#each groups as g (g.what)}
    <span>{#each g.keys as k (k)}<kbd>{k}</kbd>{/each}{g.what}</span>
  {/each}
  <span><kbd>Esc</kbd>put back</span>
</div>

<style>
  .kbar {
    position: absolute;
    left: 50%;
    bottom: var(--space-4);
    transform: translateX(-50%);
    z-index: 12;
    display: flex;
    gap: var(--space-5);
    align-items: center;
    max-width: calc(100% - 2 * var(--space-6));
    padding: var(--space-3) var(--space-5);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    font-size: var(--text-xs);
    color: var(--text-secondary);
    white-space: nowrap;
    pointer-events: none;
  }
  b {
    color: var(--text);
    font-weight: var(--weight-strong);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  kbd {
    margin-right: var(--space-2);
    padding: 0 var(--space-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
  }
</style>
