<script lang="ts">
  import type { Quota } from "../bridge";
  import { quotaAccessibleName, quotaTone, quotaTooltip } from "./quota";
  import TopTip from "./TopTip.svelte";

  /**
   * The mailbox space of an account as a 16 px ring at the end of its header
   * (card ux-79, mockups `mail-acct-quota`, `mail-acct-quota-full`): the arc
   * is the share used; above 80 percent it is orange with a "!", above 99
   * a solid red disc with a "!". Its own Tab stop; hover and focus show
   * "74% used · 6.9 GB of 9.3 GB" in the top layer; a press opens the
   * account's details.
   */
  let {
    quota,
    size,
    account,
    onopen,
  }: { quota: Quota; size: (bytes: number) => string; account: number; onopen: () => void } = $props();

  let el = $state<HTMLElement | null>(null);
  let hovering = $state(false);
  let focused = $state(false);
  let tone = $derived(quotaTone(quota));
  let arc = $derived(Math.max(0, Math.min(100, quota.percent)));
  const id = `quota-tip-${Math.random().toString(36).slice(2, 10)}`;
</script>

<button
  type="button"
  class="qr"
  class:warn={tone === "warn"}
  class:over={tone === "over"}
  bind:this={el}
  data-quota-line={account}
  data-quota-tone={tone}
  aria-label={quotaAccessibleName(quota, size)}
  aria-describedby={id}
  onclick={onopen}
  onpointerenter={() => (hovering = true)}
  onpointerleave={() => (hovering = false)}
  onfocus={(e) => (focused = e.currentTarget.matches(":focus-visible"))}
  onblur={() => (focused = false)}
>
  <svg viewBox="0 0 16 16" aria-hidden="true">
    {#if tone === "over"}
      <circle class="qd" cx="8" cy="8" r="7.5" />
      <path class="qx" d="M8 4.8v3.7" />
      <circle class="qxd" cx="8" cy="10.9" r="1" />
    {:else}
      <circle class="qt" cx="8" cy="8" r="6.5" />
      <circle class="qa" cx="8" cy="8" r="6.5" pathLength="100" stroke-dasharray="{arc} 100" transform="rotate(-90 8 8)" />
      {#if tone === "warn"}
        <path class="qx" d="M8 4.8v3.7" />
        <circle class="qxd" cx="8" cy="10.9" r="1" />
      {/if}
    {/if}
  </svg>
</button>
<TopTip {id} anchor={el} open={hovering || focused} text={quotaTooltip(quota, size)} align="right" />

<style>
  .qr {
    position: relative;
    width: 16px;
    height: 16px;
    min-height: 0;
    padding: 0;
    flex: none;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 50%;
    background: none;
    box-shadow: none;
    cursor: pointer;
  }
  /* A larger target than the 16 px ring. */
  .qr::after {
    content: "";
    position: absolute;
    inset: -4px;
    border-radius: 50%;
  }
  .qr svg {
    width: 16px;
    height: 16px;
    display: block;
    overflow: visible;
  }
  .qr:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 3px;
  }
  .qt {
    fill: none;
    stroke: var(--line-strong);
    stroke-width: 2;
  }
  .qa {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2;
  }
  .qx {
    fill: none;
    stroke-width: 1.7;
    stroke-linecap: round;
  }
  .warn .qa,
  .warn .qx {
    stroke: var(--orange-text);
  }
  .warn .qxd {
    fill: var(--orange-text);
  }
  .over .qd {
    fill: var(--danger);
  }
  .over .qx {
    stroke: var(--surface);
  }
  .over .qxd {
    fill: var(--surface);
  }
</style>
