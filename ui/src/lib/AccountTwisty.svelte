<script lang="ts">
  import Icon from "./Icon.svelte";
  import TopTip from "./TopTip.svelte";

  /**
   * The chevron of an account header in the Mail folder pane (card ux-124,
   * Design Reference `u124-head-hover`): the only part of the header that
   * collapses and expands the account's section; a click on the rest of the
   * header opens the account's Inbox. A 24 px target over the 12 px arrow,
   * laid over the start of the header (a button cannot sit inside the
   * header's button), with a "Collapse" or "Expand" tooltip above it in the top layer.
   * It is not a Tab stop of its own: the focused header collapses and
   * expands with Left and Right and carries `aria-expanded`.
   */
  let { open, account, ontoggle }: { open: boolean; account: number; ontoggle: () => void } = $props();

  let el = $state<HTMLElement | null>(null);
  let hovering = $state(false);
  const label = $derived(open ? "Collapse" : "Expand");
</script>

<button
  type="button"
  class="atw"
  tabindex="-1"
  bind:this={el}
  data-account-twisty={account}
  aria-label={label}
  onclick={ontoggle}
  onpointerenter={() => (hovering = true)}
  onpointerleave={() => (hovering = false)}
><Icon name={open ? "chevronDown" : "chevronRight"} size={12} /></button>
<TopTip anchor={el} open={hovering} text={label} side="above" />

<style>
  .atw {
    position: absolute;
    top: 50%;
    width: 24px;
    height: 24px;
    min-height: 0;
    margin-top: -12px;
    padding: 0;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }
  .atw:hover {
    background: var(--surface-pressed);
    color: var(--text);
  }
</style>
