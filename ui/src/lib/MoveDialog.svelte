<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { Account, CoreBridge, Mailbox } from "../bridge";
  import Icon from "./Icon.svelte";
  import { accountCreatesFolders } from "./folderCreate";
  import RoleIcon from "./RoleIcon.svelte";
  import { mailboxTree } from "./format";
  import { filterTree, firstChoosable, stepChoice } from "./moveTargets";
  import TreeTwisty from "./TreeTwisty.svelte";
  import { descendantIds, revealFolder, saveOpenFolders, setOpen, treeKey, visibleRows, type OpenFolders } from "./folderTree";

  /**
   * The Move to folder dialog (⇧⌘V; card p2-22): a search box over the folder
   * tree, "New folder…" and Move / Cancel, as Outlook's. Typing narrows the
   * tree, the arrow keys choose, Enter moves and Escape cancels. The current
   * folder cannot be chosen, and neither can the folders of another account:
   * moving mail between accounts is not supported yet. A new folder is
   * created under the chosen one through the operation queue and chosen at
   * once. With `goTo` it is the Go to folder dialog (Ctrl+Y, card ux-23):
   * choosing a folder opens it, every folder of the account can be chosen and
   * there is no New folder. New folder is offered when the account can
   * create folders (card ux-74) and acts on the account whose folders the
   * dialog shows.
   */
  let {
    bridge,
    account,
    accounts,
    mailboxes,
    from,
    subject,
    onmove,
    oncancel,
    oncreated,
    title = "Move to folder",
    exclude = [],
    topLevel = false,
    onmovetop,
    goTo = false,
    openFolders = $bindable(),
  }: {
    bridge: CoreBridge;
    /** The account the message is in. */
    account: Account;
    accounts: Account[];
    /** The folders of `account`. */
    mailboxes: Mailbox[];
    /** The folder the message is shown in, if any (not from search results). */
    from: number | null;
    subject: string;
    onmove: (mailboxId: number) => void;
    oncancel: () => void;
    /** A folder was created; the app adds it to its list. */
    oncreated: (mailbox: Mailbox) => void;
    /** "Move folder" when a folder is moved (card p4-19). */
    title?: string;
    /** Folders that cannot be chosen besides `from` (a moved folder and those under it). */
    exclude?: number[];
    /** Offer the top of the folder list as a destination. */
    topLevel?: boolean;
    onmovetop?: () => void;
    /** Go to folder instead of Move: `onmove` opens the folder. */
    goTo?: boolean;
    /** The open folders of the folder pane (card ux-69), shared with it. */
    openFolders: OpenFolders;
  } = $props();

  /** The top of the folder list, as a choice. */
  const TOP = -1;

  let text = $state("");
  let chosen = $state<number | null>(null);
  let others = $state<{ account: Account; mailboxes: Mailbox[] }[]>([]);
  let creating = $state(false);
  let newName = $state("");
  let error = $state<string | null>(null);
  let busy = $state(false);
  let search = $state<HTMLInputElement | null>(null);
  let nameBox = $state<HTMLInputElement | null>(null);

  // Typing in the search box shows every match, with the arrows out of the way.
  const tree = $derived(mailboxTree(mailboxes));
  const searching = $derived(text.trim() !== "");
  const shownRows = $derived(visibleRows(filterTree(tree, text), openFolders, searching));
  const shown = $derived(shownRows);
  const disabled = $derived(new Set([...(from === null ? [] : [from]), ...exclude]));
  const chosenFolder = $derived(mailboxes.find((m) => m.id === chosen) ?? null);
  const fromName = $derived(mailboxes.find((m) => m.id === from)?.name ?? null);

  /** Opens or closes a folder; a choice inside a folder being closed moves to that folder. */
  function toggle(id: number, value: boolean) {
    openFolders = setOpen(openFolders, id, value);
    saveOpenFolders(() => localStorage, openFolders);
    if (!value && chosen !== null && descendantIds(mailboxes, id).has(chosen)) chosen = id;
  }

  onMount(() => {
    // The folders above the current folder are open, as the pane shows it.
    if (from !== null) openFolders = revealFolder(openFolders, mailboxes, from);
    search?.focus();
    chosen = firstChoosable(shown, disabled);
    // Other accounts are listed, switched off, so the user sees why they cannot be chosen.
    for (const a of accounts) {
      if (a.id === account.id) continue;
      bridge
        .listMailboxes(a.id)
        .then((list) => (others = [...others, { account: a, mailboxes: list }]))
        .catch(() => {});
    }
  });

  // The choice follows the filter: it stays while it is visible, otherwise the first match is chosen.
  $effect(() => {
    if (chosen === TOP) return;
    if (chosen === null || !shown.some((n) => n.mailbox.id === chosen)) chosen = firstChoosable(shown, disabled);
  });

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      if (creating) closeCreate();
      else oncancel();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      chosen = stepChoice(shown, disabled, chosen, e.key === "ArrowDown" ? 1 : -1);
      void tick().then(() => document.getElementById(`move-${chosen}`)?.scrollIntoView({ block: "nearest" }));
    } else if ((e.key === "ArrowRight" || e.key === "ArrowLeft") && !creating && !searching && chosen !== null && chosen !== TOP && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey) {
      // Right and Left open, close and walk the tree, as in the folder pane.
      const k = treeKey(shownRows, mailboxes, chosen, e.key);
      if (k) {
        e.preventDefault();
        if (k.do === "focus") {
          chosen = k.id;
          void tick().then(() => document.getElementById(`move-${chosen}`)?.scrollIntoView({ block: "nearest" }));
        } else toggle(chosen, k.do === "open");
      }
    } else if (e.key === "Enter" && !creating) {
      e.preventDefault();
      move();
    }
  }

  function move() {
    if (chosen === TOP) onmovetop?.();
    else if (chosen !== null && !disabled.has(chosen)) onmove(chosen);
  }

  async function openCreate() {
    creating = true;
    error = null;
    newName = "";
    await tick();
    nameBox?.focus();
  }

  function closeCreate() {
    creating = false;
    error = null;
    void tick().then(() => search?.focus());
  }

  async function create(e: SubmitEvent) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    error = null;
    try {
      const made = await bridge.createMailbox(account.id, newName, chosen);
      oncreated(made);
      text = "";
      chosen = made.id;
      creating = false;
      await tick();
      document.getElementById(`move-${made.id}`)?.scrollIntoView({ block: "nearest" });
      search?.focus();
    } catch (err) {
      error = typeof err === "string" ? err : err instanceof Error ? err.message : "The folder could not be created.";
    } finally {
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dialog dlg-s" role="dialog" aria-modal="true" aria-labelledby="move-title">
    <h2 id="move-title">{title}</h2>
    {#if !goTo}
      <p class="muted from">
        Move “{subject || "(no subject)"}”{#if fromName}{" from "}{fromName}{/if} to:
      </p>
    {/if}
    <div class="searchbox">
      <Icon name="search" />
      <input
        bind:this={search}
        bind:value={text}
        type="search"
        placeholder="Search folders"
        aria-label="Search folders"
        role="combobox"
        aria-expanded="true"
        aria-controls="move-list"
        aria-activedescendant={chosen === null ? undefined : `move-${chosen}`}
        autocomplete="off"
        spellcheck="false"
      />
    </div>
    <div class="tree" id="move-list" role="listbox" aria-label="Folders">
      <div class="account-line" role="presentation">
        <span class="account-name">{account.name}</span>
        <span class="muted">{account.name !== account.username ? account.username : ""}</span>
      </div>
      {#if topLevel && text.trim() === ""}
        <div
          id="move-{TOP}"
          class="option"
          class:chosen={chosen === TOP}
          role="option"
          aria-selected={chosen === TOP}
          style:padding-left="0.7rem"
          tabindex="-1"
          onclick={() => (chosen = TOP)}
          ondblclick={() => onmovetop?.()}
          onkeydown={() => {}}
        >
          <span class="name">Top of the folder list</span>
        </div>
      {/if}
      {#each shown as node (node.mailbox.id)}
        {@const off = disabled.has(node.mailbox.id)}
        <div
          id="move-{node.mailbox.id}"
          class="option"
          class:chosen={chosen === node.mailbox.id}
          class:off
          role="option"
          aria-selected={chosen === node.mailbox.id}
          aria-disabled={off}
          style:padding-left="{0.7 + node.depth * 1.1}rem"
          tabindex="-1"
          onclick={() => !off && (chosen = node.mailbox.id)}
          ondblclick={() => !off && onmove(node.mailbox.id)}
          onkeydown={() => {}}
        >
          <TreeTwisty hasChildren={node.hasChildren && !searching} open={node.open} ontoggle={() => toggle(node.mailbox.id, !node.open)} />
          <RoleIcon role={node.mailbox.role} />
          <span class="name">{node.mailbox.name}</span>
          {#if off}<span class="note">Current folder</span>{/if}
        </div>
      {:else}
        <p class="muted none">No folder matches “{text}”.</p>
      {/each}
      {#each others as other (other.account.id)}
        <div class="account-line" role="presentation">
          <span class="account-name">{other.account.name}</span>
          <span class="muted">Other account</span>
        </div>
        {#each visibleRows(mailboxTree(other.mailboxes), openFolders) as node (node.mailbox.id)}
          <div
            class="option off"
            role="option"
            aria-selected="false"
            aria-disabled="true"
            style:padding-left="{0.7 + node.depth * 1.1}rem"
          >
            <TreeTwisty hasChildren={node.hasChildren} open={node.open} ontoggle={() => toggle(node.mailbox.id, !node.open)} />
            <RoleIcon role={node.mailbox.role} />
            <span class="name">{node.mailbox.name}</span>
          </div>
        {/each}
      {/each}
    </div>
    {#if others.length > 0 && !goTo}
      <p class="muted hint">Moving mail to another account is not available yet.</p>
    {/if}
    {#if creating}
      <form class="create" onsubmit={create}>
        <label for="move-new-name">
          {chosenFolder ? `New folder in ${chosenFolder.name}` : "New top-level folder"}
        </label>
        <div class="row">
          <input
            id="move-new-name"
            bind:this={nameBox}
            bind:value={newName}
            type="text"
            maxlength="255"
            placeholder="Folder name"
            autocomplete="off"
          />
          <button type="button" onclick={closeCreate}>Cancel</button>
          <button type="submit" class="primary" disabled={busy || newName.trim() === ""}>Create</button>
        </div>
        {#if error}<p role="alert" class="error">{error}</p>{/if}
      </form>
    {/if}
    <div class="buttons">
      {#if !goTo && accountCreatesFolders(account)}
        <button type="button" class="newfolder" onclick={openCreate} disabled={creating}>
          <Icon name="plus" /> New folder…
        </button>
      {/if}
      <span class="spacer"></span>
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="button" class="primary" onclick={move} disabled={chosen === null || creating}>{goTo ? "Go" : "Move"}</button>
    </div>
  </div>
</div>

<style>
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2 {
    margin: 0;
  }
  .from {
    margin: 0;
    font-size: var(--text-md);
  }
  .searchbox {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: 0 var(--space-4);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text-tertiary);
  }
  .searchbox:focus-within {
    border-color: var(--focus);
    outline: 2px solid var(--focus);
    outline-offset: 0;
  }
  .searchbox input {
    flex: 1;
    min-width: 0;
    height: var(--control-h);
    border: 0;
    outline: 0;
    background: none;
    box-shadow: none;
    color: var(--text);
    font: inherit;
  }
  .tree {
    height: 18rem;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    padding: var(--space-2);
  }
  .account-line {
    display: flex;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-3) var(--space-2);
    font-size: var(--text-sm);
  }
  .account-name {
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .option {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    height: var(--nav-row-h);
    padding-right: var(--space-3);
    border-radius: var(--radius-sm);
    color: var(--text);
    font-size: var(--text-md);
    cursor: default;
  }
  .option:hover:not(.off) {
    background: var(--surface-hover);
  }
  .option.chosen {
    background: var(--accent);
    color: var(--accent-text);
  }
  .option.off {
    color: var(--text-disabled);
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    font-size: var(--text-sm);
  }
  .none {
    padding: var(--space-4);
    margin: 0;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
  }
  .create {
    display: grid;
    gap: var(--space-2);
  }
  .create label {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .create .row {
    display: flex;
    gap: var(--space-3);
  }
  .create input {
    flex: 1;
    min-width: 0;
  }
  .create p {
    margin: 0;
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
  .spacer {
    flex: 1;
  }
  .newfolder {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
