<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon, { type IconName } from "./Icon.svelte";

  /** A centred empty state; see "Empty and loading states" in docs/06-design-system.md. */
  let { icon, title, text, children }: { icon: IconName; title: string; text: string; children?: Snippet } = $props();
</script>

<div class="empty">
  <span class="circle" aria-hidden="true"><Icon name={icon} size={36} /><span class="sun"></span></span>
  <h2>{title}</h2>
  <p>{text}</p>
  {@render children?.()}
</div>

<style>
  .empty {
    display: grid;
    justify-items: center;
    align-content: center;
    gap: var(--space-3);
    height: 100%;
    padding: var(--space-7);
    text-align: center;
  }
  .circle {
    position: relative;
    display: grid;
    place-items: center;
    width: 88px;
    height: 88px;
    margin-bottom: var(--space-3);
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .circle :global(.icon) {
    stroke-width: 1.2;
  }
  .sun {
    position: absolute;
    top: 14px;
    right: 14px;
    width: 12px;
    height: 12px;
    border-radius: var(--radius-full);
    background: var(--sun);
  }
  h2 {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  p {
    max-width: 34ch;
    margin: 0;
    color: var(--text-tertiary);
  }
</style>
