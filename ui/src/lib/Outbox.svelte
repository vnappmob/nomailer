<script lang="ts">
  import type { OutboxItem } from "../bridge";
  import { addressLabel } from "./format";
  import { describeWhen, isScheduled } from "./sendLater";

  let {
    items,
    onopen,
    onretry,
    onedit,
    ondiscard,
    oncancel,
    onunschedule,
    onreport,
    offline = false,
    account = () => null,
  }: {
    /** Every account's items (D50), each with its account. */
    items: (OutboxItem & { accountId?: number })[];
    /** Opens a draft whose save is waiting. */
    onopen: (draftId: number) => void;
    onretry: (draftId: number) => void;
    onedit: (draftId: number) => void;
    ondiscard: (draftId: number) => void;
    /** Takes a waiting message out of the queue and keeps it as a draft. */
    oncancel: (draftId: number) => void;
    /** Takes back a scheduled send (card p4-13): into Drafts, and open in the composer when `edit`. */
    onunschedule: (draftId: number, edit: boolean) => void;
    /** "Report" on a message not sent (card ux-127): Report a problem with it chosen in About. */
    onreport?: (item: OutboxItem & { accountId?: number }) => void;
    offline?: boolean;
    /** The account an item is marked with (name and colour), or null: with one account, none. */
    account?: (id: number) => { name: string; style: string } | null;
  } = $props();

  const owner = (item: { accountId?: number }) => (item.accountId === undefined ? null : account(item.accountId));

  /** A queued send that has not gone out: failed, deferred, or waiting for the network. */
  const waiting = (item: OutboxItem) => item.sending && (item.failed || item.attempts > 0 || offline);

  const now = $derived(Date.now());
  const scheduled = $derived(items.filter((i) => isScheduled(i, now)));
  const rest = $derived(items.filter((i) => !isScheduled(i, now)));

  function state(item: OutboxItem): string {
    if (item.failed) return item.sending ? "Not sent" : "Not saved";
    if (item.attempts > 0 && item.error) return item.sending ? "Waiting to send" : "Waiting to save";
    return item.sending ? "Sending…" : "Saving…";
  }
</script>

{#snippet mark(item: { accountId?: number })}
  {@const who = owner(item)}
  {#if who}<div class="account" style={who.style}><span class="dot" aria-hidden="true"></span>{who.name}</div>{/if}
{/snippet}

{#if scheduled.length > 0}
  <section class="outbox" aria-label="Scheduled">
    <h3>Scheduled</h3>
    <ul>
      {#each scheduled as item (item.draftId)}
        <li data-scheduled={item.draftId}>
          <div class="line"><span class="subject">{item.subject || "(no subject)"}</span></div>
          {@render mark(item)}
          <div class="meta">
            {#if item.cancelling}
              Cancelling…
            {:else}
              Scheduled for {item.sendAt === null ? "" : describeWhen(item.sendAt)}
            {/if}{item.to[0] ? ` · ${addressLabel(item.to[0])}` : ""}
          </div>
          <div class="meta">
            {item.held ? "The server holds it; NoMailer need not be running." : "NoMailer sends it, so it must be running then."}
          </div>
          {#if item.failed && item.error}<div class="error">{item.error}</div>{/if}
          {#if !item.cancelling}
            <div class="buttons">
              {#if item.failed}<button class="quiet" onclick={() => onretry(item.draftId)}>Retry</button>{/if}
              <button class="quiet" onclick={() => onunschedule(item.draftId, true)}>Edit</button>
              <button class="quiet" onclick={() => onunschedule(item.draftId, false)}>Cancel send</button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}
{#if rest.length > 0}
  <section class="outbox" aria-label="Outbox">
    <h3>Outbox</h3>
    <ul>
      {#each rest as item (item.draftId)}
        <li class:failed={item.failed}>
          <div class="line">
            {#if item.sending}
              <span class="subject">{item.subject || "(no subject)"}</span>
            {:else}
              <button class="subject link" onclick={() => onopen(item.draftId)}>{item.subject || "(no subject)"}</button>
            {/if}
          </div>
          {@render mark(item)}
          <div class="meta">
            {state(item)}{item.to[0] ? ` · ${addressLabel(item.to[0])}` : ""}
          </div>
          {#if item.error && (item.failed || item.attempts > 0)}
            <div class="error">{item.error}</div>
          {/if}
          {#if item.failed || waiting(item)}
            <div class="buttons">
              {#if item.failed}<button class="quiet" onclick={() => onretry(item.draftId)}>Retry</button>{/if}
              {#if item.sending}
                <button class="quiet" onclick={() => onedit(item.draftId)}>Edit</button>
              {/if}
              {#if item.failed && item.sending && onreport}
                <button class="quiet" onclick={() => onreport(item)} data-outbox-report>Report</button>
              {/if}
              {#if item.failed}
                <button class="quiet danger" onclick={() => ondiscard(item.draftId)}>Discard</button>
              {:else}
                <button class="quiet" onclick={() => oncancel(item.draftId)}>Cancel sending</button>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .outbox {
    border-top: 1px solid var(--line);
    padding: var(--space-3) var(--space-4);
    max-height: 40%;
    overflow: auto;
  }
  h3 {
    margin: 0 0 var(--space-3);
    font-size: var(--text-md);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    padding: var(--space-3) 0;
    font-size: var(--text-md);
  }
  /* The account of the item, with several accounts (D50): its dot and name. */
  .account {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--acct, var(--text-tertiary));
  }
  li.failed .meta {
    color: var(--danger);
  }
  .subject {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    display: block;
    max-width: 100%;
  }
  button.link {
    color: var(--text);
    font-weight: var(--weight-strong);
    text-align: left;
    justify-content: flex-start;
  }
  .meta,
  .error {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .error {
    white-space: normal;
  }
  .buttons button {
    min-height: var(--control-h-sm);
    padding: 0 var(--space-3);
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-3);
    margin-top: var(--space-2);
  }
</style>
