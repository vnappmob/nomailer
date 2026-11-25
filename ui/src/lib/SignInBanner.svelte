<script lang="ts">
  import Icon from "./Icon.svelte";

  let {
    accountName,
    username,
    server = false,
    onupdate,
    onserversettings,
  }: {
    accountName: string;
    username: string;
    /** The account signs in through the server (OAuth in the web client), not with a password. */
    server?: boolean;
    /** Opens the account's password field in Settings. */
    onupdate: () => void;
    /** Opens "Change account settings" in Settings (card ux-41); absent where the shell has none. */
    onserversettings?: () => void;
  } = $props();
</script>

<!-- The server refused the account's password (mockup "mail-error"). -->
<div class="signin-banner" role="alert">
  <span class="badge" aria-hidden="true"><Icon name="lock" /></span>
  <div class="text">
    {#if server}
      <p class="title">Sign in again as <span class="selectable">{username}</span>.</p>
    {:else}
      <p class="title">The server rejected the password for <span class="selectable">{username}</span>.</p>
    {/if}
    {#if server}
      <p>{accountName} is not syncing: the server no longer accepts this tab's sign-in.</p>
    {:else}
      <p>{accountName} is not syncing. Your changes are kept and sent once the server accepts the password again.</p>
    {/if}
  </div>
  {#if onserversettings && !server}
    <button onclick={onserversettings}>Check server settings…</button>
  {/if}
  <button class="primary" onclick={onupdate}>{server ? "Sign in again…" : "Update password…"}</button>
</div>

<style>
  .signin-banner {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    margin: var(--space-4) var(--space-5) 0;
    padding: var(--space-4) var(--space-5);
    border: 1px solid color-mix(in srgb, var(--danger) 35%, var(--danger-soft));
    border-radius: var(--radius-md);
    background: var(--danger-soft);
    color: var(--text);
    font-size: var(--text-md);
  }
  .badge {
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-full);
    background: var(--surface);
    color: var(--danger);
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  p {
    margin: 0;
    color: var(--text-secondary);
  }
  .title {
    margin-bottom: var(--space-1);
    color: var(--danger);
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  button {
    flex: none;
  }
</style>
