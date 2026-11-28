<script module lang="ts">
  /** How long a body may take before the indicator shows, so that a fast read does not flash it. */
  export const BODY_LOADING_DELAY_MS = 180;
</script>

<script lang="ts">
  import { onMount } from "svelte";
  import { FRAME_START_HEIGHT } from "./autoHeight";

  /**
   * The body area of a message card while the body is read (ux-55): it keeps
   * the height of a frame that has not loaded, so the card does not change
   * size when the body arrives, and after a short delay it says that the
   * message is loading, with a spinner and placeholder lines. The header of
   * the card is already on screen from the store.
   */
  let { delay = BODY_LOADING_DELAY_MS }: { delay?: number } = $props();

  let shown = $state(false);
  onMount(() => {
    const timer = setTimeout(() => (shown = true), delay);
    return () => clearTimeout(timer);
  });
</script>

<div class="loading" style:min-height="{FRAME_START_HEIGHT}px" aria-busy="true" data-testid="body-loading">
  {#if shown}
    <p class="status" role="status"><span class="spinner" aria-hidden="true"></span>Loading message…</p>
    <div class="lines" aria-hidden="true"><span></span><span></span><span></span></div>
  {/if}
</div>

<style>
  .loading {
    box-sizing: border-box;
    padding: var(--space-4) var(--space-5) var(--space-5);
    border-top: 1px solid var(--line);
  }
  .status {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: 0 0 var(--space-4);
    color: var(--text-secondary);
    font-size: var(--text-md);
  }
  .spinner {
    flex: none;
    width: 14px;
    height: 14px;
    border: 2px solid var(--line-strong, var(--line));
    border-top-color: var(--accent);
    border-radius: var(--radius-full);
    animation: body-spin 0.8s linear infinite;
  }
  .lines {
    display: grid;
    gap: var(--space-3);
  }
  .lines span {
    height: 10px;
    border-radius: var(--radius-sm);
    background: var(--surface-hover);
  }
  .lines span:nth-child(1) {
    width: 85%;
  }
  .lines span:nth-child(2) {
    width: 70%;
  }
  .lines span:nth-child(3) {
    width: 45%;
  }
  @keyframes body-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: none;
    }
  }
</style>
