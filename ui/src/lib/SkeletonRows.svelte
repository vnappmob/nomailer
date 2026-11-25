<script lang="ts">
  /**
   * Placeholder rows while a message list loads (ux-02 F33; "Empty and
   * loading states" in docs/06-design-system.md): the height of real rows,
   * two bars each, and still, since nothing moves on its own.
   */
  let {
    rowHeight,
    avatars,
    count = 8,
  }: {
    rowHeight: number;
    /** The list shows sender initials, so the placeholders leave room for them. */
    avatars: boolean;
    count?: number;
  } = $props();

  // Fixed widths, so the rows look like text of different lengths.
  const WIDTHS = [62, 48, 70, 55, 66, 44, 58, 50];
</script>

<div class="skeleton" role="status" aria-label="Loading messages">
  {#each Array.from({ length: count }, (_, i) => i) as i (i)}
    <div class="row" class:avatars style:height="{rowHeight}px" aria-hidden="true">
      {#if avatars}<span class="avatar"></span>{/if}
      <span class="lines">
        <span class="line top"><span class="bar" style:width="{WIDTHS[i % WIDTHS.length]}%"></span><span class="bar date"></span></span>
        <span class="bar" style:width="{(WIDTHS[(i + 3) % WIDTHS.length] ?? 50) + 20}%"></span>
      </span>
    </div>
  {/each}
</div>

<style>
  .skeleton {
    padding: 0 var(--space-3);
    overflow: hidden;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-items: center;
    gap: var(--space-3);
    box-sizing: border-box;
    padding: 0 var(--space-3) 0 var(--space-5);
  }
  .row + .row {
    border-top: 1px solid var(--line);
  }
  .row.avatars {
    grid-template-columns: var(--avatar) minmax(0, 1fr);
    padding-left: var(--space-3);
  }
  .avatar {
    width: var(--avatar);
    height: var(--avatar);
    border-radius: var(--radius-full);
    background: var(--surface-sunken);
  }
  .lines {
    display: grid;
    gap: var(--space-3);
  }
  .line {
    display: flex;
    justify-content: space-between;
    gap: var(--space-5);
  }
  .bar {
    display: block;
    height: 10px;
    border-radius: var(--radius-full);
    background: var(--surface-sunken);
  }
  .bar.date {
    flex: 0 0 2.5rem;
  }
</style>
