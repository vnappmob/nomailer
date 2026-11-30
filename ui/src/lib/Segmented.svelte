<script lang="ts" generics="T extends string">
  /** A row of mutually exclusive choices, such as Compact and Comfortable. */
  let {
    value,
    options,
    label,
    onchange,
    small = false,
  }: {
    value: T;
    options: { value: T; label: string }[];
    /** Accessible name of the group. */
    label: string;
    onchange: (value: T) => void;
    /** The height of a small control (`--control-h-sm`), beside the search filter chips. */
    small?: boolean;
  } = $props();
</script>

<div class="segmented" class:small role="radiogroup" aria-label={label}>
  {#each options as option (option.value)}
    <button
      type="button"
      role="radio"
      aria-checked={option.value === value}
      tabindex={option.value === value ? 0 : -1}
      onclick={() => onchange(option.value)}
      onkeydown={(e) => {
        const i = options.findIndex((o) => o.value === value);
        const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
        if (step === 0) return;
        e.preventDefault();
        const next = options[(i + step + options.length) % options.length];
        if (next) {
          onchange(next.value);
          const group = e.currentTarget.parentElement;
          queueMicrotask(() => group?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus());
        }
      }}>{option.label}</button
    >
  {/each}
</div>

<style>
  .segmented {
    display: inline-flex;
    flex-shrink: 0;
    padding: 2px;
    gap: 2px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
  }
  button {
    min-height: calc(var(--control-h) - 6px);
    padding: 0 var(--space-4);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .small {
    box-sizing: border-box;
    height: var(--control-h-sm);
  }
  .small button {
    min-height: 0;
    font-size: var(--text-sm);
    padding: 0 var(--space-3);
  }
  button[aria-checked="true"],
  button[aria-checked="true"]:hover:not(:disabled) {
    background: var(--surface);
    color: var(--text);
    font-weight: var(--weight-strong);
    box-shadow: var(--shadow-1);
  }
</style>
