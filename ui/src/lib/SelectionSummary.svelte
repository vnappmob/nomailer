<script lang="ts">
  import { tick } from "svelte";
  import type { CoreBridge, EmailRow, Message } from "../bridge";
  import Icon from "./Icon.svelte";
  import RemoteNotice from "./RemoteNotice.svelte";
  import { autoHeight } from "./autoHeight";
  import BodyLoading from "./BodyLoading.svelte";
  import { addressLabel, initials, longDate, readingDate, shortDate } from "./format";
  import { stackOf } from "./mailview";
  import { watchImages, type ImageChoice } from "./remoteImages";
  import { withZoom } from "./textZoom";
  import LinkChip from "./LinkChip.svelte";
  import { linkHover, type HoveredLink } from "./linkHover";
  import TextParts from "./TextParts.svelte";
  import { textLinks } from "./textLinks";
  import { showLinks } from "./mailLinks";
  import { messageSandbox } from "./messageSandbox";
  import { showMessage } from "./mailAddress";

  /**
   * The reading pane while several messages are selected (ux-50, "Selection
   * pane" in docs/06): the actions on all of them, the message shown in full,
   * and the other selected messages as a stack of cards. Only the shown
   * message's body is read; the cards are drawn from the list's rows.
   */
  let {
    bridge,
    rows,
    shown,
    canArchive,
    canDelete,
    allUnread,
    accounts = [],
    accountStyle,
    senderImages = true,
    zoom = 100,
    imagesEpoch = 0,
    onprivacy,
    onaction,
    onclear,
  }: {
    bridge: CoreBridge;
    /** The selected rows, in list order. */
    rows: EmailRow[];
    /** The row the selection says to show (the one added last); a card the user picks replaces it until this changes. */
    shown: number | null;
    /**
     * The accounts of a selection in a unified view, each with its colour as
     * an inline style (card ux-38, D50); with more than one, Move to is
     * offered only for messages of one account.
     */
    accounts?: { name: string; style: string }[];
    /** The colour style of a row's account, in a unified view: each card gets the account dot. */
    accountStyle?: (accountId: number) => string;
    canArchive: boolean;
    canDelete: boolean;
    /** Every selected message is unread, so the button marks them read; otherwise it marks them unread. */
    allUnread: boolean;
    senderImages?: boolean;
    /** Text zoom of the message, in percent (card p4-22). */
    zoom?: number;
    /** Changes when the privacy settings change; the shown message is read again. */
    imagesEpoch?: number;
    /** Opens Settings, Privacy. */
    onprivacy?: () => void;
    onaction: (action: "delete" | "archive" | "move" | "read" | "flag", anchor: HTMLElement) => void;
    onclear: () => void;
  } = $props();

  /** The card the user picked; dropped when the selection names another row. */
  let picked = $state<number | null>(null);
  $effect(() => {
    void shown;
    picked = null;
  });

  const shownId = $derived(picked !== null && rows.some((r) => r.id === picked) ? picked : shown);
  const row = $derived(rows.find((r) => r.id === shownId) ?? rows[0] ?? null);
  /** A number, so that a refresh of the rows does not read the body again. */
  const rowId = $derived(row?.id ?? null);
  const stack = $derived(stackOf(rows, rowId));

  let message = $state<Message | null>(null);
  let error = $state<string | null>(null);
  let failedImages = $state(0);
  let card = $state<HTMLElement | null>(null);
  /** The message the latest read is for; a late answer for another is dropped. */
  let reading: number | null = null;

  $effect(() => {
    const id = rowId;
    void imagesEpoch;
    if (id !== null) void read(id, false);
  });

  /** Reads the body like the reader does. It is not marked as read. */
  async function read(id: number, showImages: boolean) {
    reading = id;
    if (!showImages) message = null;
    error = null;
    failedImages = 0;
    try {
      const loaded = await bridge.loadMessage(id, showImages);
      if (reading === id) message = loaded;
    } catch (e) {
      if (reading === id) error = e instanceof Error ? e.message : String(e);
    }
  }

  /** Loads this message's remote images, or trusts its sender or domain from now on (D52). */
  async function showImages(choice: ImageChoice) {
    const m = message;
    const id = rowId;
    if (!m || id === null) return;
    try {
      const sender = m.from[0]?.email;
      if (choice === "sender" && sender) await bridge.allowImagesFrom(sender);
      if (choice === "domain" && m.trustDomain) await bridge.allowImagesFromDomain(m.trustDomain);
      await read(id, choice === "message");
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  async function pick(id: number) {
    picked = id;
    await tick();
    card?.focus();
  }

  function sender(r: EmailRow): string {
    return r.from[0] ? addressLabel(r.from[0]) : "(unknown sender)";
  }

  const from = $derived(message?.from[0] ?? row?.from[0] ?? null);
  const subject = $derived(message?.subject ?? row?.subject ?? "(no subject)");

  // The hover chip and the links of the shown message (card ux-101).
  let summary = $state<HTMLElement | null>(null);
  let hovered = $state<HoveredLink | null>(null);
  $effect(() => showLinks(message?.links));
  $effect(() => showMessage(rowId));
</script>

<div class="summary" bind:this={summary}>
  <div class="bar">
    <h2>{rows.length} messages selected</h2>
    {#if accounts.length > 1}
      <p class="from">
        From {accounts.length} accounts:{#each accounts as a, i (a.name)}{" "}<span class="acct" style={a.style}><span class="dot" aria-hidden="true"></span>{a.name}</span>{i < accounts.length - 1 ? "," : ""}{/each}
      </p>
    {/if}
    <div class="actions" role="group" aria-label="Actions on the selected messages">
      <button class="quiet" disabled={!canDelete} title={canDelete ? "Delete" : "Delete permanently from the folder itself, one message at a time"} onclick={(e) => onaction("delete", e.currentTarget)}
        ><Icon name="trash" />Delete</button
      >
      <button class="quiet" disabled={!canArchive} onclick={(e) => onaction("archive", e.currentTarget)}><Icon name="archive" />Archive</button>
      <button class="quiet" disabled={accounts.length > 1} onclick={(e) => onaction("move", e.currentTarget)}><Icon name="move" />Move to…</button>
      <button class="quiet" onclick={(e) => onaction("read", e.currentTarget)}><Icon name={allUnread ? "read" : "unread"} />{allUnread ? "Mark as read" : "Mark as unread"}</button>
      <button class="quiet" onclick={(e) => onaction("flag", e.currentTarget)}><Icon name="flag" />Flag</button>
      <button class="link clear" onclick={onclear}>Clear selection</button>
    </div>
    {#if accounts.length > 1}<p class="note">To move messages, select messages from one account.</p>{/if}
  </div>

  {#if row}
    <div class="pile">
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (focus moves here after a card is picked, so its name is read out) -->
      <section class="message-card shown" aria-label="Selected message: {subject}" tabindex="-1" bind:this={card}>
        <div class="head">
          {#if senderImages && from}<span class="avatar" aria-hidden="true">{initials(from)}</span>{/if}
          <div class="who">
            <span class="name">{from ? addressLabel(from) : "(unknown sender)"}</span>
            {#if from?.name}<span class="email">{from.email}</span>{/if}
          </div>
          {#if row.accountId !== undefined && accountStyle}<span class="dot" style={accountStyle(row.accountId)} aria-hidden="true"></span>{/if}
          <span class="date" title={longDate(message?.date ?? row.receivedAt)}>{readingDate(message?.date ?? row.receivedAt)}</span>
        </div>
        <h3 class="subject selectable">{subject}</h3>
        {#if (row.count ?? 0) > 1}<p class="conv">Newest of {row.count} messages in this conversation</p>{/if}
        {#if error}
          <p role="alert" class="state">{error}</p>
        {:else if !message}
          {#key rowId}<BodyLoading />{/key}
        {:else if message.html}
          <RemoteNotice {message} failed={failedImages} compact onchoose={(c) => void showImages(c)} onsettings={onprivacy} />
          <!-- The reader's frame (invariant 7, D36, D37): sanitized in the core, no scripts; never add `allow-scripts`. -->
          <iframe
            class="body"
            title="Message body"
            sandbox={messageSandbox(bridge)}
            referrerpolicy="no-referrer"
            srcdoc={withZoom(message.html, zoom)}
            use:autoHeight
            use:watchImages={(n) => (failedImages = n)}
            use:linkHover={(h) => (hovered = h)}
          ></iframe>
        {:else}
          <pre class="body text selectable" use:textLinks={(h) => (hovered = h)}><TextParts message={message} /></pre>
        {/if}
      </section>
      {#if stack.cards.length > 0}
        <ul class="stack" aria-label="Other selected messages">
          {#each stack.cards as r, i (r.id)}
            <li style:--level={i + 1} style:z-index={stack.cards.length - i}>
              <button
                class="card"
                aria-label="Show {sender(r)}, {r.subject ?? '(no subject)'}, {readingDate(r.receivedAt)}"
                onclick={() => void pick(r.id)}
              >
                <span class="s" class:unread={r.unread || (r.unreadCount ?? 0) > 0}
                  >{#if r.unread || (r.unreadCount ?? 0) > 0}<span class="unread-dot" aria-hidden="true"></span>{/if}{sender(r)}{#if (r.count ?? 0) > 1}<span class="count">{r.count}</span>{/if}</span
                >
                <span class="t">{r.subject ?? "(no subject)"}</span>
                {#if r.hasAttachment}<Icon name="attach" size={14} />{/if}
                {#if r.flagged}<span class="flag"><Icon name="flag" size={14} /></span>{/if}
                {#if r.accountId !== undefined && accountStyle}<span class="dot" style={accountStyle(r.accountId)}></span>{/if}
                <span class="d" title={longDate(r.receivedAt)}>{shortDate(r.receivedAt)}</span>
              </button>
            </li>
          {/each}
        </ul>
        {#if stack.more > 0}<p class="more">and {stack.more} more</p>{/if}
      {/if}
    </div>
  {/if}
  <LinkChip {hovered} anchor={summary} />
</div>

<style>
  .summary {
    height: 100%;
    overflow: auto;
    display: flex;
    flex-direction: column;
  }
  .bar {
    position: sticky;
    top: 0;
    z-index: 20;
    padding: var(--space-4) var(--space-6);
    background: var(--canvas);
    border-bottom: 1px solid var(--line);
  }
  h2 {
    margin: 0 0 var(--space-3);
    font-size: var(--text-lg);
  }
  .from,
  .note {
    margin: 0 0 var(--space-3);
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .note {
    margin: var(--space-3) 0 0;
    color: var(--text-tertiary);
  }
  .acct {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--acct, var(--text-tertiary));
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .actions .clear {
    margin-left: auto;
  }
  /* The stack comes first on the screen and the shown message last, while the
     message stays first in reading and Tab order (column-reverse only changes
     how the three parts are laid out). */
  .pile {
    display: flex;
    flex-direction: column-reverse;
    padding: var(--space-5) var(--space-6) var(--space-6);
  }
  /* The reader's message card (ux-46); it lies on top of the stack. */
  .message-card {
    position: relative;
    z-index: 10;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-1);
  }
  .message-card:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    padding: var(--space-4) var(--space-5) var(--space-2);
  }
  .avatar {
    flex: none;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-weight: var(--weight-strong);
    font-size: var(--text-md);
  }
  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .name {
    font-weight: var(--weight-strong);
  }
  .email,
  .date {
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .subject {
    margin: 0;
    padding: 0 var(--space-5) var(--space-3);
    font-size: var(--text-lg);
  }
  .conv {
    margin: calc(-1 * var(--space-2)) 0 0;
    padding: 0 var(--space-5) var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  /* The message itself sits on white "paper": senders design for a white page. */
  .body {
    display: block;
    width: 100%;
    border: 0;
    border-top: 1px solid var(--line);
    border-radius: 0 0 var(--radius-lg) var(--radius-lg);
    background: #ffffff;
  }
  .text {
    box-sizing: border-box;
    margin: 0;
    padding: var(--space-4) var(--space-5) var(--space-5);
    white-space: pre-wrap;
    font-family: var(--font-ui);
    font-size: var(--text-base);
    background: var(--surface);
    color: var(--text);
  }
  .state {
    margin: 0;
    padding: var(--space-4) var(--space-5) var(--space-5);
    border-top: 1px solid var(--line);
  }
  /* The other messages sit above the shown one like a pile of letters, the
     first of them next to it and each further one 4 px narrower on each side
     than the one below it. The list is laid out in reverse, so the DOM order
     (list order, nearest first) is also the reading order. */
  .stack {
    display: flex;
    flex-direction: column-reverse;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .stack li {
    position: relative;
    margin: 0 calc(var(--level) * var(--space-2)) calc(-1 * var(--space-3));
    background: var(--surface);
    border: 1px solid var(--line);
    border-bottom: 0;
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
    box-shadow: var(--shadow-1);
  }
  .card {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    height: auto;
    min-height: 0;
    padding: var(--space-3) var(--space-4) calc(var(--space-3) + var(--space-4));
    border: 0;
    border-radius: inherit;
    background: transparent;
    box-shadow: none;
    font-size: var(--text-md);
    font-weight: normal;
    text-align: left;
    color: var(--text);
  }
  .card:hover {
    background: var(--surface-hover);
  }
  .s {
    flex: 0 1 30%;
    min-width: 0;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .s.unread {
    font-weight: var(--weight-strong);
  }
  .unread-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--accent);
  }
  .count {
    color: var(--text-tertiary);
    font-weight: normal;
  }
  .t {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--text-secondary);
  }
  .flag {
    display: inline-flex;
    color: var(--flag);
  }
  .d {
    flex: none;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .more {
    margin: 0 0 var(--space-4);
    text-align: center;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
</style>
