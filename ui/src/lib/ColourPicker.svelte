<script lang="ts" module>
  /** The last colour chosen from each picker, by label, for the app run (as in Outlook). */
  const lastChosen = new Map<string, string>();
</script>

<script lang="ts">
  /**
   * A toolbar button that opens a popover of colour swatches (text colour and
   * highlight in the composer, card p4-18): a "none" entry, the swatches with
   * names for screen readers, and "More colours…" through the system picker.
   * The button is Outlook's (card ux-125, screen `cmp-toolbar-full`): an "A"
   * or a highlighter over a bar in the last colour chosen from it.
   */
  import Icon from "./Icon.svelte";

  let {
    label,
    noneLabel,
    colours,
    icon,
    initial,
    disabled = false,
    onpick,
  }: {
    label: string;
    noneLabel: string;
    colours: ReadonlyArray<{ name: string; value: string }>;
    /** The highlighter over the bar; without it, the letter A (text colour). */
    icon?: "highlight";
    /** The bar's colour until one is chosen. */
    initial: string;
    disabled?: boolean;
    onpick: (value: string | null) => void;
  } = $props();

  let open = $state(false);
  let wrap: HTMLSpanElement | undefined = $state();
  let chosen = $state<string | undefined>();
  const bar = $derived(chosen ?? lastChosen.get(label) ?? initial);

  function pick(v: string | null) {
    open = false;
    // "Automatic" or "No highlight" keeps the bar, as in Outlook.
    if (v !== null) {
      chosen = v;
      lastChosen.set(label, v);
    }
    onpick(v);
  }

  $effect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (wrap && e.target instanceof Node && !wrap.contains(e.target)) open = false;
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  });
</script>

<span
  class="colour-wrap"
  bind:this={wrap}
  role="presentation"
  onkeydown={(e) => {
    if (e.key === "Escape" && open) {
      e.stopPropagation();
      open = false;
    }
  }}
>
  <button
    type="button"
    title={label}
    aria-label={label}
    aria-haspopup="true"
    aria-expanded={open}
    {disabled}
    onclick={() => (open = !open)}
  >
    {#if icon}<Icon name={icon} />{:else}<span class="letter" aria-hidden="true">A</span>{/if}
    <span class="bar" data-colour={bar} style:background={bar}></span>
  </button>
  {#if open}
    <div class="colours" role="group" aria-label={label}>
      <button type="button" class="automatic" onclick={() => pick(null)}>{noneLabel}</button>
      <div class="grid">
        {#each colours as colour (colour.value)}
          <button type="button" class="swatch-button" title={colour.name} aria-label={colour.name} onclick={() => pick(colour.value)}>
            <span class="swatch" style:background={colour.value}></span>
          </button>
        {/each}
      </div>
      <label class="more">
        More colours…
        <input type="color" aria-label="More colours" onchange={(e) => pick(e.currentTarget.value)} />
      </label>
    </div>
  {/if}
</span>

<style>
  .colour-wrap {
    position: relative;
    display: inline-flex;
  }
  .colour-wrap > button {
    position: relative;
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 1px;
  }
  .letter {
    font-family: var(--font-ui);
    font-size: 13px;
    font-weight: 600;
    line-height: 1;
  }
  .colour-wrap > button :global(.icon) {
    margin-bottom: 2px;
  }
  /* A colour of the user's text: drawn as chosen, in both themes. */
  .bar {
    display: block;
    width: 16px;
    height: 3px;
    border-radius: 1px;
  }
  .swatch {
    display: inline-block;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--line-strong);
  }
  .colours {
    position: absolute;
    top: calc(100% + var(--space-2));
    left: 0;
    z-index: 10;
    padding: var(--space-3);
    background: var(--surface-raised);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 12rem;
  }
  .colours .grid {
    display: grid;
    grid-template-columns: repeat(6, auto);
    gap: var(--space-1);
  }
  .colours .swatch-button {
    padding: var(--space-1);
    min-width: 0;
    min-height: 0;
  }
  .colours .automatic {
    justify-content: flex-start;
  }
  .colours .more {
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    font-size: var(--text-sm);
  }
  .colours .more input {
    width: 32px;
    height: 24px;
    padding: 0;
    border: none;
  }
</style>
