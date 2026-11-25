<script lang="ts">
  import { onMount } from "svelte";
  import type { CalendarInfo } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { SWATCHES, normaliseHex, tokenOf } from "./colours";

  /**
   * The colour of one calendar: eight swatches and a free choice. The colour
   * shows at once; the core sends it to the server through the queue. See
   * "Calendar colours" in docs/06-design-system.md.
   */
  let {
    calendar,
    current,
    anchor,
    onpick,
    onclose,
  }: {
    calendar: CalendarInfo;
    /** The colour shown now, `#rrggbb`, or null when the calendar has none. */
    current: string | null;
    anchor: DOMRect;
    onpick: (hex: string) => void;
    onclose: () => void;
  } = $props();

  let box = $state<HTMLDivElement | null>(null);
  onMount(() => box?.focus());

  const WIDTH = 248;
  const left = $derived(Math.min(Math.max(8, anchor.left), window.innerWidth - WIDTH - 8));
  const top = $derived(Math.min(anchor.bottom + 4, window.innerHeight - 190));
  const chosen = $derived(normaliseHex(current));
  const free = $derived(chosen !== null && tokenOf(chosen) === null);
</script>

<div class="scrim" role="presentation" onclick={onclose}></div>
<div
  class="menu"
  bind:this={box}
  role="dialog"
  aria-label="Colour of {calendar.name}"
  tabindex="-1"
  style:left="{left}px"
  style:top="{top}px"
  style:width="{WIDTH}px"
  onkeydown={(e) => {
    if (e.key === "Escape") onclose();
  }}
>
  <p class="label">Colour</p>
  <div class="swatches" role="group" aria-label="Colours">
    {#each SWATCHES as s (s.token)}
      <button
        class="swatch"
        style="--c: var(--cal-{s.token})"
        aria-label={s.name}
        aria-pressed={chosen === s.hex}
        title={s.name}
        onclick={() => onpick(s.hex)}
      >
        {#if chosen === s.hex}<Icon name="check" size={14} />{/if}
      </button>
    {/each}
  </div>
  <label class="custom" class:on={free}>
    <span class="chip" style:background={free ? chosen : "conic-gradient(red, yellow, lime, aqua, blue, magenta, red)"}>
      {#if free}<Icon name="check" size={14} />{/if}
    </span>
    <span>Custom colour…</span>
    <input
      type="color"
      value={chosen ?? "#0f766e"}
      aria-label="Custom colour"
      onchange={(e) => {
        const hex = normaliseHex(e.currentTarget.value);
        if (hex) onpick(hex);
      }}
    />
  </label>
  {#if calendar.colorPending}
    <p class="hint" role="status">Waiting to be saved on the server.</p>
  {/if}
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 15;
  }
  .menu {
    position: fixed;
    z-index: 16;
    box-sizing: border-box;
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    padding: var(--space-4);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    outline: none;
  }
  .label {
    margin: 0;
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-tertiary);
  }
  .swatches {
    display: grid;
    grid-template-columns: repeat(8, 1fr);
    gap: var(--space-2);
  }
  .swatch {
    width: 24px;
    height: 24px;
    padding: 0;
    border: 2px solid transparent;
    border-radius: var(--radius-full);
    background: var(--c);
    color: var(--surface);
    display: grid;
    place-items: center;
    box-shadow: none;
  }
  .swatch[aria-pressed="true"] {
    outline: 2px solid var(--text);
    outline-offset: 1px;
  }
  .custom {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2);
    border-radius: var(--radius-md);
    font-size: var(--text-md);
    cursor: pointer;
  }
  .custom:hover {
    background: var(--surface-hover);
  }
  .chip {
    flex: none;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-full);
    display: grid;
    place-items: center;
    color: #fff;
  }
  /* The native input covers the row so a click opens the system colour panel. */
  .custom input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }
  .custom:focus-within {
    outline: 2px solid var(--focus);
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
</style>
