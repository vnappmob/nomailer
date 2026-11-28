<script lang="ts">
  import type { MailboxRole } from "../bridge";

  let { role }: { role: MailboxRole | null } = $props();

  /** Simple outline icons, drawn on a 16 by 16 grid. */
  const PATHS: Record<MailboxRole | "folder", string> = {
    inbox: "M2 9h3.5l1 2h3l1-2H14M2 9l2-6h8l2 6v4H2z",
    drafts: "M3 13l1-3 7-7 2 2-7 7zM10 4l2 2",
    sent: "M2 8l12-5-5 12-2-5zM7 10l7-7",
    archive: "M2 3h12v3H2zM3 6v7h10V6M6.5 9h3",
    junk: "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM3.8 3.8l8.4 8.4",
    trash: "M3 4h10M6 4V2.5h4V4M4.5 4l.7 9.5h5.6l.7-9.5M7 6.5v5M9 6.5v5",
    snoozed: "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM8 4.5V8l2.5 1.5",
    folder: "M2 4h4l1.5 1.5H14V13H2z",
  };
</script>

<svg class="icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
  <path d={PATHS[role ?? "folder"]} fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" stroke-linecap="round" />
</svg>

<style>
  .icon {
    flex-shrink: 0;
  }
</style>
