<script lang="ts">
  /**
   * The header of one message, the same in the single-message reader and in
   * each expanded message of a conversation (card ux-46): the sender's
   * initials or photo, the sender (a button that opens the contact card when
   * the reader can show one), the address, To and Cc, the date, and the
   * view's own buttons at the end. Every piece of text is selectable; see
   * "Message header" in docs/06-design-system.md. A message from a mailing
   * list has a quiet Unsubscribe after the sender, confirmed in a dialog
   * (card ux-59; "Unsubscribe" in the same document).
   */
  import type { Snippet } from "svelte";
  import type { Address, CoreBridge, Unsubscribe } from "../bridge";
  import AskDialog from "./AskDialog.svelte";
  import Icon from "./Icon.svelte";
  import { unsubscribeDone, unsubscribeQuestion } from "./unsubscribe";
  import { categoryStyle, type ShownCategory } from "./categories";
  import { addressLabel, addressList, initials, longDate, readingDate, senderTint } from "./format";
  import { safeImageSrc } from "./safeImage";
  import { recipientView } from "./recipientCollapse";
  import SenderCard from "./SenderCard.svelte";

  let {
    bridge,
    sender,
    to = [],
    cc = [],
    date,
    senderImages = true,
    accountId = null,
    oncompose,
    oncontact,
    onaddcontact,
    tags = [],
    actions,
    emailId = null,
    unsubscribe = null,
    importance = null,
  }: {
    bridge: CoreBridge;
    sender: Address | null;
    to?: Address[];
    cc?: Address[];
    /** Seconds since the epoch; none when unknown. */
    date: number | null;
    /** The sender's initials or photo beside the name. */
    senderImages?: boolean;
    /** The account whose address books the sender card reads; no card without one. */
    accountId?: number | null;
    oncompose?: (to: string) => void;
    oncontact?: (contactId: number) => void;
    onaddcontact?: (name: string | null, email: string) => void;
    /** Category chips under the recipients. */
    tags?: ShownCategory[];
    /** The view's buttons after the date. */
    actions?: Snippet;
    /** The message, for Unsubscribe. */
    emailId?: number | null;
    /** What Unsubscribe does for this message; none hides the button. */
    unsubscribe?: Unsubscribe | null;
    /** The sender's importance mark (card ux-21); none for normal. */
    importance?: "high" | "low" | null;
  } = $props();

  /** The Unsubscribe confirmation, while open. */
  let asking = $state(false);
  let unsubscribing = $state(false);
  let unsubscribeError = $state<string | null>(null);
  /** What was done, shown in place of the button. */
  let unsubscribed = $state<string | null>(null);
  const offer = $derived(unsubscribe && emailId !== null && bridge.unsubscribe ? unsubscribe : null);
  const senderDomain = $derived(sender?.email.includes("@") ? sender.email.slice(sender.email.lastIndexOf("@") + 1) : null);
  const question = $derived(offer ? unsubscribeQuestion(offer, senderDomain) : null);

  async function confirmUnsubscribe() {
    if (!offer || emailId === null || !bridge.unsubscribe) return;
    unsubscribing = true;
    unsubscribeError = null;
    try {
      await bridge.unsubscribe(emailId, offer.kind, offer.domain);
      unsubscribed = unsubscribeDone(offer);
      asking = false;
    } catch (e) {
      unsubscribeError = e instanceof Error ? e.message : String(e);
    } finally {
      unsubscribing = false;
    }
  }

  let cardOpen = $state(false);
  /** Which long recipient fields the user expanded (card ux-52). */
  let expanded = $state({ to: false, cc: false });
  const toView = $derived(recipientView(to, expanded.to));
  const ccView = $derived(recipientView(cc, expanded.cc));
  /** The sender's contact photo, as a `data:` URI (card p4-22). */
  let photo = $state<string | null>(null);

  // A new sender closes the card and drops the previous photo.
  $effect(() => {
    void sender?.email;
    cardOpen = false;
  });

  // The sender's photo from the user's contacts; read from the store only.
  $effect(() => {
    const address = sender?.email ?? null;
    photo = null;
    if (!address || !senderImages || !bridge.contactPhotos) return;
    bridge
      .contactPhotos([address])
      .then((photos) => {
        if (sender?.email === address) photo = photos?.[address.toLowerCase()] ?? null;
      })
      .catch(() => undefined);
  });
</script>

{#snippet more(field: "to" | "cc", name: string, hidden: number, total: number)}
  {" "}<button
    class="more"
    aria-expanded={expanded[field]}
    aria-label={expanded[field] ? `Show fewer recipients in ${name}` : `Show ${hidden} more recipients in ${name}`}
    title={`${total} recipients`}
    onclick={(e) => {
      e.stopPropagation();
      expanded[field] = !expanded[field];
    }}>{expanded[field] ? "Show less" : `and ${hidden} more`}</button
  >
{/snippet}

<div class="message-head" class:images={senderImages}>
  {#if senderImages}
    {#if photo}
      <img class="avatar photo" src={safeImageSrc(photo)} alt="" aria-hidden="true" />
    {:else}
      <span class="avatar tint-{sender ? senderTint(sender) : 1}" aria-hidden="true">{sender ? initials(sender) : "?"}</span>
    {/if}
  {/if}
  <div class="who">
    <div class="from">
      {#if sender && accountId !== null && oncompose && oncontact && onaddcontact}
        <span class="card-anchor">
          <button
            class="name sender-button"
            aria-haspopup="dialog"
            aria-expanded={cardOpen}
            title="Show contact card"
            onclick={(e) => {
              e.stopPropagation();
              cardOpen = !cardOpen;
            }}>{addressLabel(sender)}</button
          >
          {#if cardOpen}
            <SenderCard {bridge} {accountId} {sender} {oncompose} {oncontact} {onaddcontact} onclose={() => (cardOpen = false)} />
          {/if}
        </span>
      {:else if sender}<span class="name selectable">{addressLabel(sender)}</span>{:else}<span class="name">(unknown sender)</span>{/if}
      {#if sender?.name}<span class="addr selectable">{sender.email}</span>{/if}
      {#if unsubscribed}
        <span class="unsubscribed" role="status">{unsubscribed}</span>
      {:else if offer}
        <button
          class="unsubscribe"
          aria-haspopup="dialog"
          title="Unsubscribe from {offer.domain}"
          onclick={(e) => {
            e.stopPropagation();
            unsubscribeError = null;
            asking = true;
          }}>Unsubscribe</button
        >
      {/if}
    </div>
    {#if to.length > 0 || cc.length > 0}
      <div class="recipients selectable">
        {#if to.length > 0}
          <span
            ><span class="label">To</span> {addressList(toView.shown)}{#if toView.collapsible}{@render more("to", "To", toView.hidden, to.length)}{/if}</span
          >
        {/if}
        {#if cc.length > 0}
          <span
            ><span class="label">Cc</span> {addressList(ccView.shown)}{#if ccView.collapsible}{@render more("cc", "Cc", ccView.hidden, cc.length)}{/if}</span
          >
        {/if}
      </div>
    {/if}
    {#if tags.length > 0}
      <ul class="chips" aria-label="Categories">
        {#each tags as t (t.name)}
          <li class="chip-tag" style={categoryStyle(t.colour)}><span class="tag-dot" aria-hidden="true"></span>{t.name}</li>
        {/each}
      </ul>
    {/if}
  </div>
  <div class="when">
    {#if importance}
      <span class="importance {importance}" role="img" aria-label="{importance === 'high' ? 'High' : 'Low'} importance" title="{importance === 'high' ? 'High' : 'Low'} importance"
        ><Icon name={importance === "high" ? "importanceHigh" : "importanceLow"} size={12} />{importance === "high" ? "High importance" : "Low importance"}</span
      >
    {/if}
    <span class="date selectable" title={longDate(date)}>{readingDate(date)}</span>
    {@render actions?.()}
  </div>
</div>

{#if asking && question}
  <!-- Keeps clicks in the dialog from reaching the conversation card's header, which toggles. -->
  <div class="ask-host" role="presentation" onclick={(e) => e.stopPropagation()} onpointerdown={(e) => e.stopPropagation()}>
    <AskDialog
      title={question.title}
      text={question.text}
      detail={question.detail}
      action={question.action}
      busy={unsubscribing}
      error={unsubscribeError}
      onconfirm={() => void confirmUnsubscribe()}
      oncancel={() => (asking = false)}
    />
  </div>
{/if}

<style>
  /* Card ux-21: the sender's importance mark, before the date. */
  .importance {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    margin-right: var(--space-3);
    font-size: var(--text-sm);
  }
  .importance.high {
    color: var(--danger);
  }
  .importance.low {
    color: var(--text-tertiary);
  }
  .unsubscribe {
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--text-sm);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .unsubscribe:hover:not(:disabled) {
    background: none;
    color: var(--text-secondary);
  }
  .unsubscribed {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .message-head {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--space-2) var(--space-4);
  }
  .avatar {
    flex-shrink: 0;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-full);
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
  }
  .avatar.photo {
    object-fit: cover;
  }
  .tint-1 {
    background: var(--cal-1-soft);
    color: var(--cal-1-text);
  }
  .tint-2 {
    background: var(--cal-2-soft);
    color: var(--cal-2-text);
  }
  .tint-3 {
    background: var(--cal-3-soft);
    color: var(--cal-3-text);
  }
  .tint-4 {
    background: var(--cal-4-soft);
    color: var(--cal-4-text);
  }
  .who {
    flex: 1 1 14rem;
    display: grid;
    gap: var(--space-1);
    min-width: 0;
    font-size: var(--text-md);
  }
  .from {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 var(--space-3);
  }
  .name {
    font-size: var(--text-base);
    font-weight: var(--weight-strong);
  }
  .card-anchor {
    position: relative;
  }
  .sender-button {
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    /* The sender reads as a name, as in the mockup; hover shows it opens the card. */
    color: var(--text);
    font: inherit;
    font-weight: var(--weight-strong);
    text-align: left;
  }
  .sender-button:hover:not(:disabled) {
    background: none;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .name,
  .addr {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .addr {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .recipients {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--space-4);
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }
  .label {
    color: var(--text-tertiary);
  }
  .more {
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--accent-soft-text);
    font: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .more:hover:not(:disabled) {
    background: none;
  }
  .when {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--control-h);
  }
  .date {
    margin-right: var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin: var(--space-2) 0 0;
    padding: 0;
    list-style: none;
  }
  .chip-tag {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0 var(--space-3);
    border-radius: var(--radius-full);
    background: var(--c-soft);
    color: var(--c-text);
    font-size: var(--text-sm);
    line-height: 1.6;
  }
  .tag-dot {
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--c);
  }
</style>
