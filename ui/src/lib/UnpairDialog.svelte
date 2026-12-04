<script lang="ts">
  import { onMount } from "svelte";

  /**
   * Unpairing a calendars and contacts account (card ux-82,
   * `settings-acct-sheet-dav-unpair`): what changes, in the shared dialog
   * frame. Opened only when unpairing has a consequence the user would not
   * see. Unpair is an ordinary button: nothing is lost. Escape cancels.
   */
  let {
    host,
    from,
    password,
    sender,
    busy = false,
    error = null,
    onconfirm,
    oncancel,
  }: {
    /** The account's host, or its name when it has none. */
    host: string;
    /** The mail account it is paired with now. */
    from: string;
    /** It uses the mail account's password now. */
    password: boolean;
    /** The mail account that still sends its invitations, or null. */
    sender: string | null;
    busy?: boolean;
    error?: string | null;
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  let confirm = $state<HTMLButtonElement | null>(null);
  onMount(() => confirm?.focus());

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dialog dlg-s" role="alertdialog" aria-modal="true" aria-labelledby="unpair-title" data-unpair-dialog>
    <h2 id="unpair-title">Unpair from {from}?</h2>
    <p>Calendars and contacts on {host} keep working. Nothing on the server changes.</p>
    <ul>
      <li>It gets its own row in Accounts and its own group in Calendar and Contacts. It keeps its current colour.</li>
      {#if password}
        <li data-unpair-password>
          <b>Password:</b> it uses the password of {from} now. NoMailer saves that password as its own, so a later change to {from} won't reach it.
        </li>
      {/if}
      {#if sender}
        <li data-unpair-invitations="sent"><b>Invitations:</b> still sent through {sender}, because it has the same address.</li>
      {:else}
        <li data-unpair-invitations="none"><b>Invitations:</b> you can't send them from its calendars until you pair it with a mail account.</li>
      {/if}
    </ul>
    {#if error}<p role="alert" class="error">{error}</p>{/if}
    <div class="buttons">
      <button type="button" onclick={oncancel} disabled={busy}>Cancel</button>
      <button type="button" class="primary" bind:this={confirm} onclick={onconfirm} disabled={busy}>Unpair</button>
    </div>
  </div>
</div>

<style>
  /* Above the Account details sheet it is opened from. */
  .backdrop {
    z-index: 70;
  }
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  h2,
  p {
    margin: 0;
  }
  p,
  ul {
    font-size: var(--text-md);
    color: var(--text-secondary);
    line-height: 1.45;
  }
  ul {
    margin: 0;
    padding-left: 18px;
    display: grid;
    gap: 6px;
  }
  b {
    color: var(--text);
    font-weight: 600;
  }
  .error {
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-2));
  }
</style>
