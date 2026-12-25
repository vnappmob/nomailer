<script lang="ts">
  import { onMount } from "svelte";
  import type { CoreBridge, MessageLink } from "../bridge";
  import LinkWarning from "./LinkWarning.svelte";
  import Toast from "./Toast.svelte";
  import { LINK_COPIED, linkById } from "./mailLinks";
  import { setLinkFollower } from "./frameLinks";
  import { addressClicks } from "./mailAddress";

  /**
   * Asks before a suspicious link of a message opens (card ux-101, D97).
   * One per window: the shell names the clicked link by its id, and only a
   * link a message of this window lists is asked about; any other id does
   * nothing, so a forged address cannot show a warning of its own making.
   * An email address clicked in a message of this window goes to `onaddress`,
   * which opens New message (card ux-141).
   */
  let { bridge, onaddress }: { bridge: CoreBridge; onaddress: (address: string) => Promise<void> } = $props();

  let asking = $state<MessageLink | null>(null);
  let copied = $state(false);
  let failure = $state<string | null>(null);

  /** Shows the warning for the link with `id`; false when no shown message lists it. */
  export function ask(id: string): boolean {
    const link = linkById(id);
    if (!link) return false;
    asking = link;
    return true;
  }

  onMount(() => {
    // Where the webview does not ask the shell about a frame's link, the
    // click is cancelled in the frame and handed over (card ux-102).
    if (bridge.followFrameLink) setLinkFollower((href) => void bridge.followFrameLink?.(href));
    const stops: (() => void)[] = [];
    let gone = false;
    const listening = (unlisten: () => void) => {
      if (gone) unlisten();
      else stops.push(unlisten);
    };
    void bridge.onMailLink?.((id) => void ask(id)).then(listening);
    void bridge.onMailAddress?.(addressClicks((address) => onaddress(address))).then(listening);
    return () => {
      gone = true;
      for (const stop of stops) stop();
    };
  });

  function open() {
    const link = asking;
    asking = null;
    if (link) {
      bridge.openMailLink(link.url).catch((e: unknown) => {
        failure = e instanceof Error ? e.message : String((e as { message?: string })?.message ?? e);
      });
    }
  }

  function copy() {
    const link = asking;
    asking = null;
    if (!link) return;
    // Without clipboard access nothing is copied and no toast says so.
    void navigator.clipboard?.writeText(link.url).then(
      () => (copied = true),
      () => {},
    );
  }
</script>

{#if asking}
  <LinkWarning link={asking} onopen={open} oncopy={copy} onclose={() => (asking = null)} />
{/if}
{#if copied}
  <Toast text={LINK_COPIED} seconds={3} onclose={() => (copied = false)} />
{/if}
{#if failure}
  <Toast text={failure} onclose={() => (failure = null)} />
{/if}
