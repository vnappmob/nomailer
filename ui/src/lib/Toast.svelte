<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";

  /** A short notice at the bottom centre of the window with one action, such as Undo (docs/06, Toast). */
  let {
    text,
    action,
    onaction,
    onclose,
    seconds = 8,
    icon,
  }: {
    text: string;
    action?: string;
    onaction?: () => void;
    onclose: () => void;
    /** It closes by itself after this long. */
    seconds?: number;
    /** A check before the text: something finished (card ux-127). */
    icon?: "check";
  } = $props();

  onMount(() => {
    const timer = setTimeout(onclose, seconds * 1000);
    return () => clearTimeout(timer);
  });
</script>

<div class="toast" role="status" aria-live="polite">
  {#if icon}<span class="icon" aria-hidden="true"><Icon name={icon} size={14} /></span>{/if}
  <span class="text">{text}</span>
  {#if action && onaction}
    <button class="act" onclick={onaction}>{action}</button>
  {/if}
  <button class="x" aria-label="Dismiss" onclick={onclose}>×</button>
</div>

<style>
  .toast {
    position: fixed;
    left: 50%;
    bottom: calc(var(--statusbar-h) + var(--space-5));
    z-index: 30;
    display: flex;
    align-items: center;
    gap: var(--space-4);
    max-width: min(560px, calc(100vw - 2 * var(--space-5)));
    padding: var(--space-3) var(--space-3) var(--space-3) var(--space-5);
    transform: translateX(-50%);
    border-radius: var(--radius-lg);
    background: var(--text);
    color: var(--surface);
    box-shadow: var(--shadow-2);
    font-size: var(--text-md);
  }
  .icon {
    display: grid;
    margin-right: calc(-1 * var(--space-2));
    color: var(--accent-soft, var(--surface));
  }
  .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  button {
    min-height: 26px;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: inherit;
  }
  button:hover:not(:disabled) {
    background: color-mix(in srgb, var(--surface) 16%, transparent);
  }
  .act {
    font-weight: var(--weight-strong);
    text-decoration: underline;
  }
  .x {
    opacity: 0.7;
    font-size: var(--text-lg);
    line-height: 1;
  }
</style>
