<script lang="ts">
  import { refusedPim } from "./refusedStore.svelte";
  import type { CategoryDef, CoreBridge, EmailRow, Invitation, Message, OfficeFile, ReplyMode, ReportSummary, SaveAllResult } from "../bridge";
  import { NOT_DOWNLOADED } from "./offlineMail";
  import { shownAll } from "./categories";
  import { loadPrefs } from "./prefs";
  import { receiptNotice, type ReceiptNotice } from "./receiptBar";
  import AttachmentBar from "./AttachmentBar.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import { withZoom } from "./textZoom";
  import InvitationCard from "./InvitationCard.svelte";
  import Icon from "./Icon.svelte";
  import MessageHeader from "./MessageHeader.svelte";
  import Thread from "./Thread.svelte";
  import { autoHeight } from "./autoHeight";
  import BodyLoading from "./BodyLoading.svelte";
  import RemoteNotice from "./RemoteNotice.svelte";
  import SensitivityBar from "./SensitivityBar.svelte";
  import { watchImages, type ImageChoice } from "./remoteImages";
  import { longDate } from "./format";
  import LinkChip from "./LinkChip.svelte";
  import { linkHover, type HoveredLink } from "./linkHover";
  import TextParts from "./TextParts.svelte";
  import { textLinks } from "./textLinks";
  import { showLinks } from "./mailLinks";
  import { messageSandbox } from "./messageSandbox";
  import { showMessage } from "./mailAddress";

  let {
    bridge,
    row,
    thread,
    message,
    loading,
    error,
    notDownloaded = false,
    confirmDestroy,
    senderImages = true,
    accountId = null,
    oncompose,
    oncontact,
    onaddcontact,
    onreply,
    onopened,
    onconfirm,
    oncancel,
    onattachment,
    onshowimages,
    onprivacy,
    categories = [],
    oncategorize,
    onfollowup,
    readOnly = false,
    invitationCard = true,
    invitationToken = 0,
    oninvitation,
    compactInvitation = false,
    ondragattachment,
    officeFile,
    onsaveall,
    onprint,
    zoom = 100,
    imagesEpoch = 0,
    onmute,
    onopenevent,
  }: {
    /** Shows a stored event in the Calendar module (an invitation card's Open in Calendar). */
    onopenevent?: (eventId: number, recurrenceId: string | null) => void;
    /** Text zoom of the message, in percent (card p4-22). */
    zoom?: number;
    /** Changes when the privacy settings change; the conversation view renders its messages again. */
    imagesEpoch?: number;
    /** Mutes or unmutes the conversation (card p4-22); no button without it. */
    onmute?: (muted: boolean) => void;
    /** The account's master list of categories (card p4-23). */
    categories?: CategoryDef[];
    /** Opens the Categorize menu at the tag button. */
    oncategorize?: (anchor: HTMLElement) => void;
    /** Opens the Follow up menu at the flag button. */
    onfollowup?: (anchor: HTMLElement) => void;
    bridge: CoreBridge;
    row: EmailRow;
    /** The conversation's messages, oldest first, when it has more than one. */
    thread: EmailRow[];
    message: Message | null;
    loading: boolean;
    error: string | null;
    /** The error is that the contents are not on this computer and the server is out of reach (card ux-36). */
    notDownloaded?: boolean;
    /** Asking whether to delete the message permanently. */
    confirmDestroy: boolean;
    /** The sender's initials beside the name, as in the message list. */
    senderImages?: boolean;
    /** The account whose address books the sender card reads; no card without one. */
    accountId?: number | null;
    /** Write to these addresses ("Name <address>, ..."). */
    oncompose?: (to: string) => void;
    oncontact?: (contactId: number) => void;
    onaddcontact?: (name: string | null, email: string) => void;
    onreply: (mode: ReplyMode) => void;
    /** A message of the conversation was expanded. */
    onopened: (row: EmailRow) => void;
    onconfirm: () => void;
    oncancel: () => void;
    /** Saves or opens an attachment; resolves to a short status text. */
    onattachment: (emailId: number, index: number, open: boolean) => Promise<string | null>;
    /** Loads this message's remote images, or trusts its sender or domain from now on (D52). */
    onshowimages?: (choice: ImageChoice) => void;
    /** Opens Settings, Privacy. */
    onprivacy?: () => void;
    /** A message file or a message in a read-only view: no reply buttons, no invitation card (card p4-20). */
    readOnly?: boolean;
    /** False in the message window, whose capability grants no calendar commands (card ux-88): no invitation card; answer from the main window. */
    invitationCard?: boolean;
    /** Changes when the calendar changed elsewhere, so the invitation card reads again (card ux-90). */
    invitationToken?: number;
    /** The invitation the card read, or null (card ux-90). */
    oninvitation?: (invitation: Invitation | null) => void;
    /** Shows a cancelled meeting as two compact rows (the message window, card ux-90). */
    compactInvitation?: boolean;
    /** Saves the attachments with these indexes into one folder (card ux-26); no "Save all…" without it. */
    onsaveall?: (emailId: number, indexes: number[]) => Promise<SaveAllResult | null>;
    /** Starts dragging an attachment out of the window as a file (desktop only). */
    ondragattachment?: (emailId: number, index: number) => void;
    /** How the shell names an attachment of what is shown, where it is no stored message (card ux-142). */
    officeFile?: (index: number) => OfficeFile;
    /** Prints the message; a button shows beside the reply buttons when given. */
    onprint?: () => void;
  } = $props();

  /** The Forward menu (card p4-22). */
  let forwardMenu = $state<{ x: number; y: number } | null>(null);
  /** Allowed images the frame could not load (card ux-45). */
  let failedImages = $state(0);

  // A new document starts without the previous one's failed images.
  $effect(() => {
    void message?.html;
    failedImages = 0;
  });

  // A new message starts without the previous one's status.
  $effect(() => {
    void row.id;
    forwardMenu = null;
  });

  let allFiles = $derived(message?.attachments ?? []);
  const sender = $derived((message?.from ?? row.from)[0] ?? null);
  const tags = $derived(shownAll(row.categories, categories));

  /** The read-receipt bar (card p4-14): shown while the request waits for an answer. */
  let receiptBar = $state(false);
  let receipt = $state<ReceiptNotice>({ text: "", warn: false });
  let receiptBusy = $state(false);
  let receiptError = $state<string | null>(null);
  /** A received delivery or read report. */
  let report = $state<ReportSummary | null>(null);
  /** The message the receipt state and report were asked for, once per opening. */
  let askedFor: number | null = null;
  $effect(() => {
    const id = row.id;
    const single = thread.length <= 1;
    if (!message || !single) {
      if (askedFor !== id) {
        receiptBar = false;
        report = null;
      }
      return;
    }
    if (askedFor === id) return;
    askedFor = id;
    receiptBar = false;
    receiptError = null;
    report = null;
    let prefs;
    try {
      prefs = loadPrefs(() => localStorage);
    } catch {
      prefs = null;
    }
    bridge
      .receiptState(id, prefs?.readReceipts ?? "ask", prefs?.receiptsOutside ?? false)
      .then((answer) => {
        if (askedFor !== id) return;
        receipt = receiptNotice(answer);
        receiptBar = answer.state === "ask";
      })
      .catch(() => {});
    bridge
      .reportSummary(id)
      .then((r) => {
        if (askedFor === id) report = r;
      })
      .catch(() => {});
  });

  async function answerReceipt(send: boolean) {
    receiptBusy = true;
    receiptError = null;
    try {
      await bridge.answerReceipt(row.id, send);
      receiptBar = false;
    } catch (e) {
      receiptError = e instanceof Error ? e.message : String(e);
    } finally {
      receiptBusy = false;
    }
  }

  /** A read report's time in the user's zone. */
  function reportLine(text: string, at: number | null): string {
    return at === null ? text : `${text} at ${longDate(at)}`;
  }

  // The real destination of the hovered link, and the links the warning of
  // card ux-101 may ask about while this message is shown.
  let article = $state<HTMLElement | null>(null);
  let hovered = $state<HoveredLink | null>(null);
  $effect(() => showLinks(message?.links));
  $effect(() => showMessage(row.id));
</script>

<!-- One message scrolls as one pane, header included (ux-06); a conversation keeps its own scroll under the subject.
     tabindex -1: Firefox makes a scroll container a tab stop of its own, one more than WebKit; F6 reaches the pane. -->
<article class="reader" class:single={thread.length <= 1} tabindex="-1" bind:this={article}>
  <header>
    {#if confirmDestroy}
      <div class="confirm notice" role="alertdialog" aria-label="Delete permanently">
        <span>Delete this message permanently? This cannot be undone.</span>
        <button onclick={oncancel}>Cancel</button>
        <button class="primary danger" onclick={onconfirm}>Delete permanently</button>
      </div>
    {/if}
    <h2 class="selectable">{message?.subject ?? row.subject ?? "(no subject)"}</h2>
    {#if thread.length > 1}
      <p class="count">{thread.length} messages in this conversation. Reply acts on the newest; flag, move and delete act on all of them in this folder.</p>
    {/if}
  </header>
  {#if thread.length > 1}
    <Thread
      {bridge}
      rows={thread}
      {onopened}
      {zoom}
      epoch={imagesEpoch}
      {onprivacy}
      {senderImages}
      {accountId}
      {oncompose}
      {oncontact}
      {onaddcontact}
      {onattachment}
      {onsaveall}
      {ondragattachment}
    />
  {:else}
    <!-- The message is one card, header and body together, as each message of a conversation (ux-46). -->
    <section class="message-card" aria-label="Message">
      <div class="head-area">
        {#key row.id}
          <MessageHeader
            {bridge}
            {sender}
            to={message?.to ?? []}
            cc={message?.cc ?? []}
            date={message?.date ?? row.receivedAt}
            {senderImages}
            {accountId}
            {oncompose}
            {oncontact}
            {onaddcontact}
            {tags}
            actions={readerActions}
            emailId={row.id}
            unsubscribe={message?.unsubscribe ?? null}
            importance={message?.importance ?? row.importance ?? null}
          />
        {/key}
        {#if allFiles.length > 0}
          {#key row.id}
            <AttachmentBar
              {bridge}
              emailId={row.id}
              attachments={allFiles}
              {readOnly}
              onattachment={(index, open) => onattachment(row.id, index, open)}
              onsaveall={onsaveall && ((indexes) => onsaveall(row.id, indexes))}
              {officeFile}
              ondrag={ondragattachment && ((index) => ondragattachment(row.id, index))}
            />
          {/key}
        {/if}
        {#if message && bridge.calendar.available && !readOnly && invitationCard}
          <InvitationCard calendar={bridge.calendar} emailId={row.id} {onopenevent} ondismissrefused={(r) => void refusedPim.dismiss(bridge, r).catch(() => {})} reloadToken={invitationToken} onloaded={oninvitation} compact={compactInvitation} />
        {/if}
      </div>
      {#if error && notDownloaded}
        <div class="notice not-downloaded" role="status" data-not-downloaded><Icon name="info" /><span>{NOT_DOWNLOADED}</span></div>
      {:else if error}
        <p role="alert" class="error">{error}</p>
      {:else if loading || !message}
        {#key row.id}<BodyLoading />{/key}
      {:else}
        {#if message.sensitivity}<SensitivityBar level={message.sensitivity} />{/if}
        {#if receiptBar}
          <div class="notice receipt" class:warn={receipt.warn} role="region" aria-label="Read receipt">
            <Icon name={receipt.warn ? "shield" : "info"} /><span class="receipt-text">{receipt.text}</span>
            <span class="actions">
              <button class="primary" disabled={receiptBusy} onclick={() => void answerReceipt(true)}>Send receipt</button>
              <button class="quiet" disabled={receiptBusy} onclick={() => void answerReceipt(false)}>Don't send</button>
            </span>
            {#if receiptError}<span class="receipt-error" role="alert">{receiptError}</span>{/if}
          </div>
        {/if}
        {#if report && report.lines.length > 0}
          <ul class="report" aria-label={report.kind === "read" ? "Read report" : "Delivery report"}>
            {#each report.lines as line, i (i)}
              <li class="report-line {line.status}">
                <span class="report-icon"
                  ><Icon name={line.status === "delivered" || line.status === "read" ? "check" : line.status === "failed" || line.status === "delayed" ? "info" : "mail"} size={14} /></span
                >{reportLine(line.text, line.at)}
              </li>
            {/each}
          </ul>
        {/if}
        {#if message.html}
          <RemoteNotice {message} failed={failedImages} compact onchoose={onshowimages} onsettings={onprivacy} />
          <!--
            Sanitized in the core (invariant 7). No scripts, forms, popups or
            navigation of the window; `allow-same-origin` lets the pane read the
            document's height, so the frame is as tall as the message and the pane
            scrolls once, as in the conversation view (D36, extended to this frame
            by D37). Never add `allow-scripts` beside it. The document also
            carries its own Content Security Policy.
          -->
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
      {/if}
    </section>
    <LinkChip {hovered} anchor={article} />
  {/if}
</article>

{#snippet readerActions()}
  {#if message && onprint}
    <button class="quiet icon-only" title="Print" aria-label="Print" onclick={onprint}><Icon name="print" /></button>
  {/if}
  {#if message && !readOnly}
    <button class="quiet icon-only" title="Reply" aria-label="Reply" onclick={() => onreply("reply")}><Icon name="reply" /></button>
    <button class="quiet icon-only" title="Reply all" aria-label="Reply all" onclick={() => onreply("replyAll")}><Icon name="replyAll" /></button>
    <button class="quiet icon-only" title="Forward" aria-label="Forward" onclick={() => onreply("forward")}><Icon name="forward" /></button>
    <button
      class="quiet icon-only narrow"
      title="Forward options"
      aria-label="Forward options"
      aria-haspopup="menu"
      aria-expanded={forwardMenu !== null}
      onclick={(e) => {
        const box = e.currentTarget.getBoundingClientRect();
        forwardMenu = { x: box.left, y: box.bottom };
      }}><Icon name="chevronDown" size={14} /></button
    >
  {/if}
  {#if onmute && !readOnly}
    <button
      class="quiet icon-only"
      class:muted-on={row.muted}
      title={row.muted ? "Unmute conversation" : "Mute conversation"}
      aria-label={row.muted ? "Unmute conversation" : "Mute conversation"}
      aria-pressed={row.muted ?? false}
      onclick={() => onmute(!row.muted)}><Icon name={row.muted ? "bellOff" : "bell"} /></button
    >
  {/if}
  {#if onfollowup}
    <button
      class="quiet icon-only"
      class:flagged={row.flagged}
      title="Follow up"
      aria-label="Follow up"
      aria-haspopup="menu"
      onclick={(e) => onfollowup(e.currentTarget)}><Icon name="flag" /></button
    >
  {/if}
  {#if oncategorize}
    <button
      class="quiet icon-only"
      title="Categorize"
      aria-label="Categorize"
      aria-haspopup="menu"
      onclick={(e) => oncategorize(e.currentTarget)}><Icon name="tag" /></button
    >
  {/if}
{/snippet}

{#if forwardMenu}
  <ContextMenu
    x={forwardMenu.x}
    y={forwardMenu.y}
    label="Forward"
    items={[
      { label: "Forward", onselect: () => { forwardMenu = null; onreply("forward"); } },
      { label: "Forward as attachment", onselect: () => { forwardMenu = null; onreply("forwardAttachment"); } },
    ]}
    onclose={() => (forwardMenu = null)}
  />
{/if}

<style>
  .reader {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    background: var(--canvas);
  }
  header {
    padding: var(--space-6) var(--space-6) var(--space-4);
  }
  /* A single message: the frame is as tall as its document and the reader
     scrolls, so the header scrolls away with the message (ux-06). */
  .reader.single {
    overflow-y: auto;
  }
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    margin-bottom: var(--space-4);
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-md);
  }
  .confirm span {
    flex: 1;
  }
  h2 {
    margin: 0;
    font-size: var(--text-xl);
    font-weight: var(--weight-strong);
    line-height: 1.25;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  .count {
    margin: var(--space-2) 0 0;
    font-size: var(--text-md);
    color: var(--text-tertiary);
  }
  .narrow {
    width: 20px;
    margin-left: calc(-1 * var(--space-2));
  }
  .muted-on {
    color: var(--accent);
  }
  .icon-only {
    width: var(--control-h);
    padding: 0;
  }
  /* One message is one card on the canvas, header and body together, as each
     message of a conversation (ux-46). Not `overflow: hidden`: the contact
     card opens over its edge; the body rounds its own bottom corners. */
  .message-card {
    /* Fills what is left of the pane from the start (ux-55), so the card does
       not grow when the body arrives; a taller message grows it past the pane. */
    flex: 1 0 auto;
    margin: 0 var(--space-6) var(--space-6);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-1);
  }
  .head-area {
    padding: var(--space-4) var(--space-5);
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
  /* Tab reaches the message (a frame); show where the focus went. */
  iframe.body:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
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
  .flagged {
    color: var(--flag);
  }
  .receipt {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    margin: 0 var(--space-5) var(--space-4);
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-sm);
  }
  .receipt-text {
    flex: 1;
  }
  .receipt.warn .receipt-text {
    font-weight: var(--weight-strong);
  }
  .receipt .actions {
    display: inline-flex;
    gap: var(--space-2);
  }
  .receipt-error {
    flex-basis: 100%;
    color: var(--danger);
  }
  .report {
    margin: 0 var(--space-5) var(--space-4);
    padding: var(--space-3) var(--space-4);
    list-style: none;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    font-size: var(--text-sm);
  }
  .report-line {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .report-icon {
    display: inline-flex;
    color: var(--text-tertiary);
  }
  .delivered .report-icon,
  .read .report-icon {
    color: var(--accent);
  }
  .failed .report-icon {
    color: var(--danger);
  }
  .delayed .report-icon {
    color: var(--sun-text);
  }
  .not-downloaded {
    margin: var(--space-4) var(--space-5);
  }
  .error {
    margin: 0;
    padding: var(--space-4) var(--space-5) var(--space-5);
    border-top: 1px solid var(--line);
  }
</style>
