<script lang="ts">
  /**
   * The sensitivity the sender marked a message with (card ux-97, D96), above
   * the remote-content notice: a label for the reader only. Nothing is
   * enforced; forwarding and printing stay allowed. Told apart from the
   * bordered notices by shape: no border, a bar on the left, a shield and a
   * level tag.
   */
  import Icon from "./Icon.svelte";
  import type { Sensitivity } from "../bridge";

  let { level }: { level: Exclude<Sensitivity, "normal"> } = $props();

  const NAMES = { personal: "Personal", private: "Private", confidential: "Confidential" } as const;
  const name = $derived(NAMES[level]);
</script>

<div class="sensitivity {level}" role="note" aria-label="Sensitivity: {name}" data-testid="sensitivity-bar">
  <Icon name="shield" size={16} />
  <span class="level">{name}</span>
  <span class="text">Please treat this as {name}.</span>
</div>

<style>
  .sensitivity {
    display: flex;
    align-items: center;
    gap: 10px;
    /* As the remote-content notice below it in the reading pane. */
    margin: 0 var(--space-5) var(--space-3);
    padding: 7px 12px 7px 10px;
    border: 0;
    border-left: 4px solid var(--sensitivity-bar);
    border-radius: 0 var(--radius-md) var(--radius-md) 0;
    background: var(--sensitivity-1);
    color: var(--sensitivity-text);
    font-size: var(--text-md);
    line-height: 1.35;
  }
  .level {
    display: inline-flex;
    flex: none;
    align-items: center;
    height: 20px;
    padding: 0 8px;
    border-radius: 999px;
    box-shadow: inset 0 0 0 1px currentColor;
    font: 650 var(--text-xs) var(--font-ui);
    letter-spacing: 0.02em;
  }
  .text {
    min-width: 0;
  }
  .private {
    background: var(--sensitivity-2);
    font-weight: 600;
  }
  .confidential {
    background: var(--sensitivity-3);
    color: var(--sensitivity-3-text);
    font-weight: 650;
  }
  .confidential :global(.icon) {
    fill: currentColor;
  }
  .confidential .level {
    box-shadow: none;
    background: var(--sensitivity-3-text);
    color: var(--sensitivity-3);
  }
</style>
