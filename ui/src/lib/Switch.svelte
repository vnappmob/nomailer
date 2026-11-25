<script lang="ts">
  /** Toggle switch; see "Settings controls" in docs/06-design-system.md. */
  let {
    checked,
    label,
    disabled = false,
    onchange,
  }: {
    checked: boolean;
    /** Accessible name; the visible label is usually beside the switch. */
    label: string;
    disabled?: boolean;
    onchange: (checked: boolean) => void;
  } = $props();
</script>

<button
  type="button"
  class="switch"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  {disabled}
  onclick={() => onchange(!checked)}
><span class="knob" aria-hidden="true"></span></button>

<style>
  .switch {
    position: relative;
    flex-shrink: 0;
    width: 32px;
    min-height: 0;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-full);
    background: var(--line-strong);
    /* The off track alone is 1.6:1 against the page; the ring makes the
       control's edge reach the 3:1 of WCAG 2.2 1.4.11 (ux-01). */
    box-shadow: inset 0 0 0 1px var(--text-tertiary);
    transition: background var(--duration-fast) var(--ease);
  }
  .switch:hover:not(:disabled) {
    background: var(--text-disabled);
  }
  .switch[aria-checked="true"],
  .switch[aria-checked="true"]:hover:not(:disabled) {
    background: var(--accent);
    box-shadow: none;
  }
  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 14px;
    height: 14px;
    border-radius: var(--radius-full);
    background: var(--surface);
    box-shadow: var(--shadow-1);
    transition: transform var(--duration) var(--ease);
  }
  .switch[aria-checked="true"] .knob {
    transform: translateX(14px);
    background: var(--accent-text);
  }
  :global(:root[data-theme="light"]) .switch[aria-checked="true"] .knob {
    background: var(--surface);
  }
</style>
