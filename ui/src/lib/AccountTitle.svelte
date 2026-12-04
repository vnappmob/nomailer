<script lang="ts">
  import { onMount } from "svelte";
  import { accountHeadTitle } from "./accountHead";
  import TopTip from "./TopTip.svelte";

  /**
   * The title of an account header (card ux-79): the name, or the address when
   * they are the same, cut with an ellipsis. The address shows as a tooltip on
   * hover of the title and on keyboard focus of the header that holds it; an
   * address that is the title shows one only when it is cut.
   */
  let { name, address }: { name: string; address: string } = $props();

  let el = $state<HTMLElement | null>(null);
  let hovering = $state(false);
  let focused = $state(false);
  let cut = $state(false);
  let head = $derived(accountHeadTitle(name, address));
  let text = $derived(head.tip ?? (cut ? head.title : null));
  const id = `acct-tip-${Math.random().toString(36).slice(2, 10)}`;

  function measure() {
    cut = !!el && el.scrollWidth > el.clientWidth;
  }

  onMount(() => {
    // The header around the title (a button) takes the focus; its keyboard focus opens the tip.
    const host = el?.closest<HTMLElement>("button, [tabindex]") ?? null;
    if (!host) return;
    const on = () => {
      measure();
      focused = host.matches(":focus-visible");
    };
    const off = () => (focused = false);
    host.addEventListener("focus", on);
    host.addEventListener("blur", off);
    return () => {
      host.removeEventListener("focus", on);
      host.removeEventListener("blur", off);
    };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<span
  class="title"
  bind:this={el}
  data-account-title
  aria-describedby={text !== null ? id : undefined}
  onpointerenter={() => {
    measure();
    hovering = true;
  }}
  onpointerleave={() => (hovering = false)}>{head.title}</span
><TopTip {id} anchor={el} open={(hovering || focused) && text !== null} text={text ?? ""} />

<style>
  .title {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
