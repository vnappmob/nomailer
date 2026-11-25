<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import Icon from "../lib/Icon.svelte";
  import { ACCOUNT_COLOURS, COLOUR_NAMES } from "../lib/accounts";
  import { focusOrigin } from "../lib/focusOrigin";

  /**
   * The colour of one account in Settings, Accounts (D50): the eight
   * calendar colours in a small popover opened from the account's colour
   * dot. A local preference of the device, stored at once. See "Multiple
   * accounts" in docs/06-design-system.md.
   */
  let {
    name,
    current,
    anchor,
    onpick,
    onclose,
  }: {
    /** The account's name, for the popover's label. */
    name: string;
    /** The colour token shown now, 1 to 8. */
    current: number | null;
    anchor: DOMRect;
    onpick: (colour: number) => void;
    onclose: () => void;
  } = $props();

  // Escape, a pick or a click outside gives the focus back to the colour dot.
  onDestroy(focusOrigin());
  let box = $state<HTMLDivElement | null>(null);

  const WIDTH = 248;
  const HEIGHT = 84;
  const left = $derived(Math.max(8, Math.min(anchor.right - WIDTH, window.innerWidth - WIDTH - 8)));
  const top = $derived(anchor.bottom + 4 + HEIGHT > window.innerHeight ? Math.max(8, anchor.top - HEIGHT - 4) : anchor.bottom + 4);

  function swatches(): HTMLButtonElement[] {
    return box ? [...box.querySelectorAll<HTMLButtonElement>("button")] : [];
  }

  onMount(() => {
    const list = swatches();
    (list.find((b) => b.getAttribute("aria-checked") === "true") ?? list[0])?.focus();
  });

  /** A radio group: the arrow keys move between the colours, Home and End go to the ends. */
  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      onclose();
      return;
    }
    const list = swatches();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    const to =
      e.key === "ArrowRight" || e.key === "ArrowDown"
        ? (i + 1) % list.length
        : e.key === "ArrowLeft" || e.key === "ArrowUp"
          ? (i - 1 + list.length) % list.length
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? list.length - 1
              : null;
    if (to === null) return;
    e.preventDefault();
    list[to]?.focus();
  }
</script>

<div class="scrim" role="presentation" onclick={onclose}></div>
<!-- svelte-ignore a11y_interactive_supports_focus (the focus is on a colour inside it) -->
<div
  class="popover"
  bind:this={box}
  role="dialog"
  aria-label="Colour of {name}"
  style:left="{left}px"
  style:top="{top}px"
  style:width="{WIDTH}px"
  onkeydown={keydown}
>
  <p class="label" id="account-colour-label">Colour</p>
  <div class="swatches" role="radiogroup" aria-labelledby="account-colour-label">
    {#each ACCOUNT_COLOURS as c, i (c)}
      <button
        type="button"
        role="radio"
        class="swatch"
        style="--c: var(--cal-{c})"
        aria-label={COLOUR_NAMES[i]}
        aria-checked={current === c}
        tabindex={current === c || (current === null && i === 0) ? 0 : -1}
        title={COLOUR_NAMES[i]}
        onclick={() => onpick(c)}
      >
        {#if current === c}<Icon name="check" size={14} />{/if}
      </button>
    {/each}
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 15;
  }
  .popover {
    position: fixed;
    z-index: 16;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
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
    min-width: 24px;
    height: 24px;
    min-height: 24px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-full);
    background: var(--c);
    color: var(--accent-text);
    box-shadow: none;
  }
  .swatch:hover:not(:disabled) {
    background: var(--c);
    filter: brightness(1.08);
  }
  .swatch[aria-checked="true"] {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
</style>
