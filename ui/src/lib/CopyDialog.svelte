<script lang="ts">
  import { onMount } from "svelte";
  import type { Account, Mailbox } from "../bridge";
  import { mailboxTree } from "./format";
  import { copyTargets, descendants, stillListing } from "./copyFolder";

  /**
   * "Copy to account…" on a folder, or a folder dropped on another
   * account's folder (card ux-61, D66): the account and folder the copy
   * goes into, and whether subfolders come along. The copy runs as an
   * import job; its progress is in Settings, Import data files. Escape
   * cancels.
   */
  let {
    folder,
    folders,
    sourceAccountId,
    accounts,
    foldersOf,
    initialAccount = null,
    initialParent = null,
    error = null,
    busy = false,
    oncopy,
    oncancel,
  }: {
    folder: Mailbox;
    /** The folders of the source account. */
    folders: Mailbox[];
    sourceAccountId: number;
    accounts: Account[];
    foldersOf: (accountId: number) => Mailbox[];
    initialAccount?: number | null;
    initialParent?: number | null;
    error?: string | null;
    busy?: boolean;
    oncopy: (targetAccount: number, targetParent: number | null, includeSubfolders: boolean) => void;
    oncancel: () => void;
  } = $props();

  let targetsList = $derived(copyTargets(accounts, sourceAccountId));
  let target = $state<number | null>(null);
  /** The chosen folder by id, or "" for the top level (a select's value). */
  let parent = $state<string>("");
  let below = $derived(descendants(folders, folder));
  let include = $state(true);
  let select = $state<HTMLSelectElement | null>(null);
  let count = $derived(folder.total ?? 0);

  /** Server folders of the target account that can take mail. */
  let parents = $derived(
    target === null
      ? []
      : mailboxTree(foldersOf(target).filter((m) => !m.local && !m.readOnly)).filter(
          (n) => !n.mailbox.rights || n.mailbox.rights.includes("mayCreateChild"),
        ),
  );
  let listing = $derived(stillListing(include ? [folder, ...below] : [folder]));

  onMount(() => {
    const initial = targetsList.find((a) => a.id === initialAccount) ?? targetsList[0];
    target = initial?.id ?? null;
    parent = initialParent !== null && initial?.id === initialAccount ? String(initialParent) : "";
    select?.focus();
  });

  function label(a: Account): string {
    return a.name !== a.username ? `${a.name} · ${a.username}` : a.name;
  }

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
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="copy-title" aria-describedby="copy-text" data-copy-dialog>
    <form
      class="frame"
      onsubmit={(e) => {
        e.preventDefault();
        if (target !== null && listing.length === 0 && !busy) oncopy(target, parent === "" ? null : Number(parent), include && below.length > 0);
      }}
    >
      <h2 id="copy-title">Copy to another account</h2>
      <p id="copy-text">
        {count === 1 ? "The message" : "The " + count.toLocaleString("en-US") + " messages"} in “{folder.name}” are copied with
        their read state, flags and dates. The folder here is not changed.
      </p>
      {#if targetsList.length === 0}
        <p class="muted">Add another mail account first; a folder can be copied only to one of your own accounts.</p>
      {:else}
        <label for="copy-account">Account</label>
        <select
          id="copy-account"
          bind:this={select}
          bind:value={target}
          onchange={() => (parent = "")}
        >
          {#each targetsList as a (a.id)}
            <option value={a.id}>{label(a)}</option>
          {/each}
        </select>
        <label for="copy-parent">Copy into</label>
        <select id="copy-parent" bind:value={parent}>
          <option value="">Top level</option>
          {#each parents as n (n.mailbox.id)}
            <option value={String(n.mailbox.id)}>{" ".repeat(n.depth + 1)}{n.mailbox.name}</option>
          {/each}
        </select>
        {#if below.length > 0}
          <label class="choice"
            ><input type="checkbox" bind:checked={include} />Include subfolders<span class="muted"
              >({below.length})</span
            ></label
          >
        {/if}
        {#if listing.length > 0}
          <p class="note" data-copy-listing>
            “{listing.join("”, “")}” {listing.length === 1 ? "is" : "are"} still downloading {listing.length === 1 ? "its" : "their"}
            message list. Copy {listing.length === 1 ? "it" : "them"} when the list is complete.
          </p>
        {:else}
          <p class="muted">
            If “{folder.name}” already exists there, the messages go into it and those it already has are skipped.
          </p>
        {/if}
      {/if}
      {#if error}<p role="alert" class="error">{error}</p>{/if}
      <div class="buttons">
        <button type="button" onclick={oncancel}>Cancel</button>
        <button type="submit" class="primary" disabled={target === null || listing.length > 0 || busy}>Copy</button>
      </div>
    </form>
  </div>
</div>

<style>
  .dialog {
    width: min(28rem, 92vw);
  }
  .frame {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2,
  p {
    margin: 0;
  }
  label {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text);
  }
  .muted {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .note {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .error {
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
</style>
