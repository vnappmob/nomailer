<script lang="ts">
  /**
   * A [?] that shows a short explanation (approved design, card p5-09): it
   * opens on hover, on Tab focus and on click (a click focuses it); Escape
   * or moving focus away closes it. The text is fixed UI copy or a reason
   * the core wrote, shown as text.
   */
  let {
    label,
    text,
    align = "left",
    up = false,
  }: {
    /** The accessible name of the button. */
    label: string;
    text: string;
    /** Which edge of the [?] the bubble lines up with. */
    align?: "left" | "right";
    /** Open above the [?] instead of below. */
    up?: boolean;
  } = $props();

  let open = $state(false);
  const id = `help-${Math.random().toString(36).slice(2, 10)}`;

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape" && open) {
      // Closes the tip only, not the dialog around it.
      e.stopPropagation();
      e.preventDefault();
      open = false;
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      open = !open;
    }
  }
</script>

<span class="help" class:right={align === "right"} class:up class:open>
  <span
    class="q"
    tabindex="0"
    role="button"
    aria-label={label}
    aria-describedby={id}
    aria-expanded={open}
    onclick={() => (open = !open)}
    onfocus={() => (open = true)}
    onblur={() => (open = false)}
    onkeydown={keydown}>?</span
  >
  <span class="pop" role="tooltip" {id}>{text}</span>
</span>

<style>
  .help {
    position: relative;
    display: inline-flex;
    vertical-align: middle;
    margin-left: 4px;
    flex: none;
  }
  .q {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 10.5px;
    font-weight: 700;
    line-height: 1;
    color: var(--text-secondary);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--line-strong);
    cursor: help;
    user-select: none;
  }
  .help:hover .q,
  .help:focus-within .q,
  .help.open .q {
    color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .q:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .pop {
    display: none;
    position: absolute;
    z-index: 40;
    top: calc(100% + 6px);
    left: -10px;
    width: 300px;
    max-width: min(300px, 80vw);
    padding: 8px 10px;
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    box-shadow: var(--shadow-2);
    color: var(--text);
    font-size: var(--text-sm);
    font-weight: 400;
    line-height: 1.45;
    white-space: normal;
    text-align: left;
    letter-spacing: 0;
    text-transform: none;
  }
  /* Keeps the bubble open while the pointer crosses the gap. */
  .pop::before {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    top: -8px;
    height: 8px;
  }
  .help.right .pop {
    left: auto;
    right: -10px;
  }
  .help.up .pop {
    top: auto;
    bottom: calc(100% + 6px);
  }
  .help.up .pop::before {
    top: auto;
    bottom: -8px;
  }
  .help:hover .pop,
  .help.open .pop {
    display: block;
  }
</style>
