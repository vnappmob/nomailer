<script lang="ts">
  /**
   * "Server says" (card p5-12): what a server said about a refused sign-in,
   * as plain text, with each `https:` address a link that opens in the
   * system browser through the bridge. Other schemes stay text.
   */
  import type { CoreBridge } from "../bridge";
  import { linkParts } from "./signInProfile";

  let { bridge, text }: { bridge: CoreBridge; text: string } = $props();
  let parts = $derived(linkParts(text));
</script>

<span class="says" data-server-says
  >Server says: <q
    >{#each parts as part, i (i)}{#if part.url}<a
          href={part.url}
          onclick={(e) => {
            e.preventDefault();
            if (part.url) void bridge.openLink(part.url);
          }}>{part.text}</a
        >{:else}{part.text}{/if}{/each}</q
  ></span
>

<style>
  .says {
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }
  q {
    color: var(--text);
  }
  a {
    color: var(--accent);
  }
</style>
