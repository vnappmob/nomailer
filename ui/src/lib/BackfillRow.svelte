<script lang="ts">
  import { announced, progressPercent, progressText } from "./backfill";

  /**
   * The end of a folder whose messages are still being downloaded in the
   * background (card ux-33, D49): the count and a bar, in place of the old
   * Load older. Not selectable; a screen reader hears it at most once a
   * minute. See "Mail sync coverage" in docs/06-design-system.md.
   */
  let {
    stored,
    total,
    offline = false,
    rowHeight = 56,
  }: {
    stored: number;
    total: number | null;
    offline?: boolean;
    rowHeight?: number;
  } = $props();

  const text = $derived(progressText(stored, total, offline));
  const percent = $derived(offline ? null : progressPercent(stored, total));
  let spoken = $state<{ text: string; at: number } | null>(null);
  $effect(() => {
    spoken = announced(spoken, text, Date.now());
  });
</script>

<div class="backfill" style:min-height="{rowHeight}px" data-backfill={offline ? "offline" : "running"}>
  <span class="text" aria-hidden="true">{text}</span>
  {#if percent !== null}
    <span class="bar" aria-hidden="true"><span class="fill" style:width="{percent}%"></span></span>
  {/if}
  <span class="visually-hidden" role="status">{spoken?.text ?? ""}</span>
</div>

<style>
  .backfill {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    padding: 0 var(--space-4);
    color: var(--text-secondary);
    font-size: var(--text-sm);
    user-select: none;
    -webkit-user-select: none;
  }
  .bar {
    display: block;
    width: 12rem;
    max-width: 100%;
    height: 6px;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width 0.3s ease;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @media (prefers-reduced-motion: reduce) {
    .fill {
      transition: none;
    }
  }
</style>
