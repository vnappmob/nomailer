<script lang="ts">
  /**
   * A toolbar button that opens a popover of colour swatches (text colour and
   * highlight in the composer, card p4-18): a "none" entry, the swatches with
   * names for screen readers, and "More colours…" through the system picker.
   */
  import Icon from "./Icon.svelte";

  let {
    label,
    noneLabel,
    colours,
    value,
    icon,
    disabled = false,
    onpick,
  }: {
    label: string;
    noneLabel: string;
    colours: ReadonlyArray<{ name: string; value: string }>;
    /** The colour at the cursor, or null. */
    value: string | null;
    /** Shown beside the swatch, for highlight; text colour shows the swatch alone. */
    icon?: "highlight";
    disabled?: boolean;
    onpick: (value: string | null) => void;
  } = $props();

  let open = $state(false);
  let wrap: HTMLSpanElement | undefined = $state();

  function pick(v: string | null) {
    open = false;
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
    {#if icon}<Icon name={icon} />{/if}
    <span class="swatch current" class:auto={!value} class:under={!!icon} style:background={value ?? undefined}></span>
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
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .swatch {
    display: inline-block;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--line-strong);
  }
  .swatch.current {
    width: 14px;
    height: 14px;
  }
  .swatch.current.under {
    width: 10px;
    height: 10px;
  }
  .swatch.auto {
    background: var(--text);
  }
  .swatch.auto.under {
    background: transparent;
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
