<script lang="ts">
  import type { Quota } from "../bridge";
  import { fileSize } from "./format";
  import { quotaAdvice } from "./quota";

  /**
   * How full the mailbox is (card p4-15): one line and a bar at the foot of
   * the folder pane. Hidden when the server reports no quota. From 90 percent
   * the line turns to a warning that says what to do; at the limit, to an
   * error.
   */
  let {
    quota,
    account = null,
  }: {
    quota: Quota | null;
    /** The account's name, shown with several accounts: the meter is the selected folder's account's (D50). */
    account?: string | null;
  } = $props();
  const advice = $derived(quota ? quotaAdvice(quota) : null);
</script>

{#if quota}
  <div class="quota" class:near={quota.level === "near"} class:full={quota.level === "full"} data-quota={quota.level}>
    <div class="line">
      <span class="used">{account ? `${account} · ` : ""}{fileSize(quota.used)} of {fileSize(quota.limit)} used</span>
      <span class="percent">{quota.percent}%</span>
    </div>
    <div class="bar" role="progressbar" aria-label="Mailbox space used" aria-valuemin="0" aria-valuemax="100" aria-valuenow={quota.percent}>
      <span class="fill" style:width="{quota.percent}%"></span>
    </div>
    {#if advice}<p class="advice" role={quota.level === "full" ? "alert" : "status"}>{advice}</p>{/if}
  </div>
{/if}

<style>
  .used {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .quota {
    padding: var(--space-3) var(--space-4);
    border-top: 1px solid var(--line);
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .line {
    display: flex;
    justify-content: space-between;
    gap: var(--space-3);
    margin-bottom: var(--space-2);
  }
  .bar {
    height: 4px;
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .near .fill {
    background: var(--sun-text);
  }
  .near .line {
    color: var(--sun-text);
  }
  .full .fill {
    background: var(--danger);
  }
  .full .line {
    color: var(--danger);
  }
  .advice {
    margin: var(--space-2) 0 0;
    white-space: normal;
  }
  .full .advice {
    color: var(--danger);
  }
</style>
