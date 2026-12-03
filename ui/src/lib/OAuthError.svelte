<script lang="ts">
  /**
   * An OAuth sign-in problem as a red result block (card ux-62, mockup
   * `settings-add-account-microsoft-error`): a title, a sentence, and when
   * the incoming server refused the token its row and its own words.
   */
  import type { CoreBridge } from "../bridge";
  import Icon from "./Icon.svelte";
  import ServerSays from "./ServerSays.svelte";
  import { pieces, type ErrorView } from "./oauthSignIn";

  let { bridge, error, incoming = null }: { bridge: CoreBridge; error: ErrorView; incoming?: string | null } = $props();
</script>

<div class="res" role="alert" data-oauth-error>
  <div class="r1">
    <span class="c" aria-hidden="true"><Icon name={error.icon} size={14} /></span>
    <div>
      <b>{error.title}</b>
      <small
        >{#each pieces(error.text, error.strong) as p, i (i)}{#if p.strong}<strong>{p.text}</strong>{:else}{p.text}{/if}{/each}</small
      >
    </div>
  </div>
  {#if (error.refused && incoming) || error.serverSays}
    <dl>
      {#if error.refused && incoming}
        <dt>Incoming (IMAP)</dt>
        <dd>{incoming}</dd>
        <dd class="no">Refused</dd>
      {/if}
      {#if error.serverSays}<dd class="say"><ServerSays {bridge} text={error.serverSays} /></dd>{/if}
    </dl>
  {/if}
</div>

<style>
  .res {
    border: 1px solid var(--danger);
    border-radius: var(--radius-md);
    background: var(--surface);
    overflow: hidden;
    font-size: var(--text-sm);
  }
  .r1 {
    display: flex;
    gap: var(--space-3);
    align-items: flex-start;
    padding: var(--space-2) var(--space-3);
    background: var(--danger-soft);
    color: var(--danger);
  }
  .c {
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-full);
    display: grid;
    place-items: center;
    background: var(--danger);
    color: var(--surface);
  }
  b {
    display: block;
    font-weight: var(--weight-strong);
    font-size: var(--text-md);
  }
  small {
    display: block;
    color: var(--danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  strong {
    font-weight: var(--weight-strong);
  }
  dl {
    margin: 0;
    display: grid;
    grid-template-columns: 116px 1fr auto;
    gap: var(--space-1) var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--line);
  }
  dt {
    color: var(--text-tertiary);
  }
  dd {
    margin: 0;
    color: var(--text);
    overflow-wrap: anywhere;
  }
  dd.no {
    color: var(--danger);
    font-weight: var(--weight-strong);
  }
  dd.say {
    grid-column: 1 / -1;
  }
</style>
