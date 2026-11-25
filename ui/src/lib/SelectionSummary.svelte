<script lang="ts">
  import Icon from "./Icon.svelte";

  /** The reading pane while several messages are selected: what is selected and the actions on all of it. */
  let {
    count,
    senders,
    canArchive,
    canDelete,
    allUnread,
    accounts = [],
    onaction,
    onclear,
  }: {
    /**
     * The accounts of a selection in a unified view, each with its colour as
     * an inline style (card ux-38, D50); with more than one, Move to is
     * offered only for messages of one account.
     */
    accounts?: { name: string; style: string }[];
    count: number;
    /** Sender names, for "From A, B and C". */
    senders: string;
    canArchive: boolean;
    canDelete: boolean;
    /** Every selected message is unread, so the button marks them read; otherwise it marks them unread. */
    allUnread: boolean;
    onaction: (action: "delete" | "archive" | "move" | "read" | "flag", anchor: HTMLElement) => void;
    onclear: () => void;
  } = $props();
</script>

<div class="summary">
  <div class="stack" aria-hidden="true"><span class="card"></span><span class="card front">{count}</span></div>
  <h2>{count} messages selected</h2>
  {#if accounts.length > 1}
    <p class="from">
      From {accounts.length} accounts:{#each accounts as a, i (a.name)}{" "}<span class="acct" style={a.style}><span class="dot" aria-hidden="true"></span>{a.name}</span>{i < accounts.length - 1 ? "," : ""}{/each}
    </p>
  {:else if senders}<p class="from">From {senders}</p>{/if}
  <div class="actions" role="group" aria-label="Actions on the selected messages">
    <button disabled={!canDelete} title={canDelete ? "Delete" : "Delete permanently from the folder itself, one message at a time"} onclick={(e) => onaction("delete", e.currentTarget)}
      ><Icon name="trash" size={18} />Delete</button
    >
    <button disabled={!canArchive} onclick={(e) => onaction("archive", e.currentTarget)}><Icon name="archive" size={18} />Archive</button>
    <button disabled={accounts.length > 1} onclick={(e) => onaction("move", e.currentTarget)}><Icon name="move" size={18} />Move to…</button>
    <button onclick={(e) => onaction("read", e.currentTarget)}><Icon name={allUnread ? "read" : "unread"} size={18} />{allUnread ? "Mark as read" : "Mark as unread"}</button>
    <button onclick={(e) => onaction("flag", e.currentTarget)}><Icon name="flag" size={18} />Flag</button>
  </div>
  {#if accounts.length > 1}<p class="note">To move messages, select messages from one account.</p>{/if}
  <button class="link" onclick={onclear}>Clear selection</button>
</div>

<style>
  .summary {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-4);
    padding: var(--space-6);
    text-align: center;
  }
  .stack {
    position: relative;
    width: 76px;
    height: 56px;
    margin-bottom: var(--space-4);
  }
  .card {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: var(--shadow-1);
  }
  .card:first-child {
    transform: translate(4px, -5px) rotate(3deg);
  }
  .front {
    color: var(--accent);
    font-size: var(--text-xl);
    font-weight: var(--weight-strong);
  }
  h2 {
    margin: 0;
    font-size: var(--text-xl);
  }
  .acct {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--acct, var(--text-tertiary));
  }
  .note {
    margin: 0;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .from {
    margin: 0;
    color: var(--text-secondary);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--space-3);
    margin-top: var(--space-4);
  }
  .actions button {
    flex-direction: column;
    gap: var(--space-2);
    min-width: 84px;
    min-height: 64px;
    background: var(--surface);
  }
</style>
