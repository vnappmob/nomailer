<script lang="ts">
  /** A sign-in profile's help page (card p5-12), opened in the system browser through the bridge. */
  import type { CoreBridge } from "../bridge";
  import Icon from "./Icon.svelte";
  import { HELP_LINK, isHttps } from "./signInProfile";

  let { bridge, url }: { bridge: CoreBridge; url: string } = $props();
</script>

{#if isHttps(url)}
  <a
    class="help-link"
    href={url}
    data-help-link
    onclick={(e) => {
      e.preventDefault();
      void bridge.openLink(url);
    }}>{HELP_LINK}<Icon name="external" size={11} /></a
  >
{/if}

<style>
  .help-link {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    margin-top: 4px;
    font-size: var(--text-sm);
    color: var(--accent);
  }
</style>
