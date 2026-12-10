<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import Icon from "./Icon.svelte";
  import type { PaneNote } from "./paneNotes";

  /**
   * The info button stuck to the foot of the Calendar and Contacts side
   * lists (card ux-113, approved screens quiet-cal and quiet-contacts). It
   * holds what the list no longer prints: which accounts have no calendars
   * or address books. Icon only; it takes the accent colour while an account
   * is hidden from the list. Rendered only when `notes` is not empty.
   *
   * Opens on hover (after 300 ms) or click; a click keeps it open until a
   * click outside or Escape, which returns focus to the button. The popover
   * is a non-modal dialog in `body`, placed above the button with fixed
   * coordinates, so neither the scrolling pane nor the content beside it
   * covers it. The same sentences are in a hidden
   * description the list points at with `aria-describedby`.
   */
  let {
    id,
    label,
    notes,
    accent = false,
    onsettings,
    bleed = "0px",
  }: {
    /** Prefix of the element ids, unique in the window. */
    id: string;
    /** "About calendars: 1 account has none". */
    label: string;
    notes: readonly PaneNote[];
    accent?: boolean;
    /** Opens the settings of an account ("Account settings…"). */
    onsettings?: (accountId: number) => void;
    /** The padding of the scrolling pane around the strip, so it spans the pane and sticks to its foot: WebKit keeps a sticky box inside the
     * pane's padding, hence the negative `bottom` too. A length or a `var()`. */
    bleed?: string;
  } = $props();

  let pinned = $state(false);
  let hovering = $state(false);
  let button = $state<HTMLElement | null>(null);
  let pop = $state<HTMLElement | null>(null);
  let place = $state<{ left: number; bottom: number } | null>(null);
  const open = $derived(pinned || hovering);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const EDGE = 8;

  async function position() {
    await tick();
    if (!button) return;
    const q = button.getBoundingClientRect();
    const width = pop?.offsetWidth ?? 300;
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    place = { left: Math.max(EDGE, Math.min(q.left, vw - EDGE - width)), bottom: vh - q.top + 6 };
  }

  $effect(() => {
    if (open) void position();
    else place = null;
  });

  function enter() {
    clearTimeout(timer);
    timer = setTimeout(() => (hovering = true), 300);
  }
  function leave() {
    clearTimeout(timer);
    timer = setTimeout(() => (hovering = false), 150);
  }
  function close(refocus: boolean) {
    pinned = false;
    hovering = false;
    if (refocus) button?.focus();
  }
  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape" && open) {
      e.stopPropagation();
      e.preventDefault();
      close(true);
    }
  }
  function outside(e: PointerEvent) {
    if (!open) return;
    const t = e.target as Node;
    if (button?.contains(t) || pop?.contains(t)) return;
    close(false);
  }
  /**
   * The popover lives in `body` (card ux-122): the sticky strip is a stacking
   * context, so inside it the popover's z-index only counts within the strip,
   * and in Calendar the grid, painted later, covered the part beyond the pane.
   */
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return { destroy: () => node.remove() };
  }
  onDestroy(() => clearTimeout(timer));
</script>

<svelte:window onpointerdown={outside} onresize={() => open && void position()} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="foot" data-pane-info onpointerenter={enter} onpointerleave={leave} onkeydown={keydown} style:margin="0 calc(-1 * {bleed}) calc(-1 * {bleed})" style:bottom="calc(-1 * {bleed})">
  <button
    bind:this={button}
    type="button"
    class="ib"
    class:on={open}
    class:accent
    aria-label={label}
    aria-haspopup="dialog"
    aria-expanded={open}
    aria-controls="{id}-pop"
    onclick={() => (pinned = !pinned)}><Icon name="info" size={16} /></button
  >
  <span id="{id}-desc" class="sr">{notes.map((n) => `${n.name} ${n.text}`).join(" ")}</span>
  {#if open}
    <div
      id="{id}-pop"
      class="pop"
      role="dialog"
      tabindex="-1"
      aria-label={label.split(":")[0]}
      bind:this={pop}
      use:portal
      style:left={place ? `${place.left}px` : undefined}
      style:bottom={place ? `${place.bottom}px` : undefined}
      style:visibility={place ? undefined : "hidden"}
      onpointerenter={enter}
      onpointerleave={leave}
      onkeydown={keydown}
    >
      <ul>
        {#each notes as n (n.accountId)}
          <li><span class="ab" aria-hidden="true"></span><span><b>{n.name}</b> {n.text}</span></li>
        {/each}
      </ul>
      {#if onsettings}
        <div class="act">
          <button type="button" class="link" onclick={() => { close(false); const first = notes[0]; if (first) onsettings(first.accountId); }}>Account settings…</button>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .foot {
    position: sticky;
    bottom: 0;
    display: flex;
    align-items: center;
    height: 36px;
    flex: none;
    padding: 0 var(--space-3);
    border-top: 1px solid var(--line);
    background: var(--pane-folders);
  }
  .ib {
    width: 28px;
    height: 28px;
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    display: grid;
    place-items: center;
    color: var(--text-tertiary);
    cursor: pointer;
  }
  .ib.accent {
    color: var(--accent);
  }
  .ib:hover,
  .ib.on {
    background: var(--surface-pressed);
    color: var(--text);
  }
  .ib.accent:hover,
  .ib.accent.on {
    color: var(--accent);
  }
  .ib:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 1px;
  }
  .pop {
    position: fixed;
    z-index: 40;
    box-sizing: border-box;
    width: 300px;
    max-width: calc(100vw - 16px);
    padding: 12px 14px;
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    box-shadow: var(--shadow-2);
    color: var(--text);
    font-size: var(--text-sm);
    line-height: 1.45;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 8px;
  }
  li {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    color: var(--text-secondary);
  }
  li b {
    color: var(--text);
    font-weight: 600;
  }
  .ab {
    width: 3px;
    align-self: stretch;
    border-radius: 2px;
    flex: none;
    background: var(--line-strong);
  }
  .act {
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .link {
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--accent);
    cursor: pointer;
  }
  .link:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
