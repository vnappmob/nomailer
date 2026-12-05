<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { getBridge, type CoreBridge, type EmailRow, type Message, type ReplyMode } from "../bridge";
  import { listedAttachments } from "../lib/attachmentList";
  import type { ImageChoice } from "../lib/remoteImages";
  import { readingDate } from "../lib/format";
  import Icon from "../lib/Icon.svelte";
  import { printDocument } from "../lib/print";
  import { messagePrintDocument } from "../lib/printDoc";
  import PrintView from "../lib/PrintView.svelte";
  import Reader from "../lib/Reader.svelte";
  import { emailIdFromSearch, messageWindowTitle } from "../lib/messageWindow";
  import { loadPrefs, refreshAppearance, savePref } from "../lib/prefs";
  import { zoomKey, zoomStep } from "../lib/textZoom";
  import { IS_MAC } from "../lib/shortcuts";

  /** Text zoom of the message (card p4-22), shared with the main window through the preferences. */
  let zoom = $state(loadPrefs(() => localStorage).textZoom);

  /**
   * A message in a window of its own (card p4-20): the reading pane's header
   * and frame with the reading actions. It reads the message through the
   * same command as the main window and changes it through the queue; Reply,
   * Reply all and Forward open a composer window. Move to... stays in the
   * main window, which knows the folders. See "Message window" in
   * docs/06-design-system.md.
   */
  let bridge = $state<CoreBridge | null>(null);
  let message = $state<Message | null>(null);
  let emailId = $state(0);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let flagged = $state(false);
  let unread = $state(false);
  let confirmDelete = $state(false);
  let stopMenu: (() => void) | undefined;
  let stopSettings: (() => void) | undefined;

  const row = $derived<EmailRow>({
    id: emailId,
    subject: message?.subject ?? null,
    from: message?.from ?? [],
    receivedAt: message?.date ?? null,
    unread,
    flagged,
    preview: null,
  });
  const title = $derived(messageWindowTitle(message?.subject ?? null));

  $effect(() => {
    document.title = title;
  });

  const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

  onMount(async () => {
    try {
      const id = emailIdFromSearch(window.location.search);
      if (id === null) throw new Error("This window was opened without a message.");
      const b = await getBridge();
      emailId = id;
      message = await b.loadMessage(id);
      bridge = b;
      // Printing from the menu bar goes to the window that has the focus.
      stopMenu = await b.onMenuCommand((action) => {
        if (action === "print") void print();
      });
      // A privacy change renders the message again under it (card ux-45).
      stopSettings = await b.onSettingsChanged((topic) => {
        if (topic === "privacy") void act(async () => (message = await b.loadMessage(id)));
      });
    } catch (e) {
      error = text(e);
    }
  });
  onDestroy(() => {
    stopMenu?.();
    stopSettings?.();
  });

  /** "Show images" on this message, or trusting its sender or domain (D52). */
  async function showImages(choice: ImageChoice) {
    const b = bridge;
    if (!b || emailId === null || !message) return;
    const id = emailId;
    const m = message;
    await act(async () => {
      const sender = m.from[0]?.email;
      if (choice === "sender" && sender) await b.allowImagesFrom(sender);
      if (choice === "domain" && m.trustDomain) await b.allowImagesFromDomain(m.trustDomain);
      message = await b.loadMessage(id, choice === "message");
    });
  }

  async function act(work: () => Promise<unknown>) {
    notice = null;
    try {
      await work();
    } catch (e) {
      notice = text(e);
    }
  }

  async function reply(mode: ReplyMode) {
    const b = bridge;
    if (!b) return;
    await act(async () => {
      const draft = await b.createReply(emailId, mode);
      await b.openComposer(draft.id);
    });
  }

  async function attachment(_id: number, index: number, open: boolean): Promise<string | null> {
    if (!bridge) return null;
    try {
      const name = await bridge.saveAttachment(emailId, index, open);
      if (name === null) return null;
      return open ? `Opened ${name}.` : `Saved ${name}.`;
    } catch (e) {
      return text(e);
    }
  }

  async function print() {
    const b = bridge;
    const m = message;
    if (!b || !m) return;
    await act(() =>
      printDocument(
        b,
        messagePrintDocument({
          subject: m.subject,
          from: m.from,
          to: m.to,
          cc: m.cc,
          date: readingDate(m.date),
          attachments: listedAttachments(m.attachments, false).map((a) => a.name),
          html: m.html,
          text: m.text,
        }),
      ),
    );
  }

  async function saveAs() {
    const b = bridge;
    if (!b) return;
    await act(async () => {
      const name = await b.saveEml(emailId);
      if (name) notice = `Saved ${name}.`;
    });
  }

  async function toggleFlag() {
    const b = bridge;
    if (!b) return;
    await act(async () => {
      await b.setFlagged(emailId, !flagged);
      flagged = !flagged;
    });
  }

  async function toggleRead() {
    const b = bridge;
    if (!b) return;
    await act(async () => {
      await b.setRead(emailId, unread);
      unread = !unread;
    });
  }

  async function remove() {
    const b = bridge;
    if (!b) return;
    confirmDelete = false;
    await act(async () => {
      await b.deleteEmail(emailId);
      await b.closeMessageWindow();
    });
  }

  function keydown(e: KeyboardEvent) {
    const z = zoomKey(e, IS_MAC);
    if (z !== null) {
      e.preventDefault();
      zoom = zoomStep(loadPrefs(() => localStorage).textZoom, z);
      savePref(() => localStorage, "textZoom", zoom);
      refreshAppearance();
      return;
    }
    if (e.target instanceof Element && e.target.closest("input, textarea, select, [contenteditable]")) return;
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "Escape" && !mod) {
      e.preventDefault();
      void bridge?.closeMessageWindow();
    } else if (mod && !e.altKey && e.key.toLowerCase() === "r") {
      e.preventDefault();
      void reply(e.shiftKey ? "replyAll" : "reply");
    } else if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "j") {
      e.preventDefault();
      void reply("forward");
    } else if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "p") {
      e.preventDefault();
      void print();
    } else if (!mod && (e.key === "Delete" || e.key === "Backspace")) {
      e.preventDefault();
      confirmDelete = true;
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="window">
  <header class="titlebar" data-tauri-drag-region>{title}</header>
  <main>
    {#if error}
      <p role="alert" class="error problem">{error}</p>
    {:else if bridge && message}
      <div class="tools" role="toolbar" aria-label="Message actions">
        <button class="quiet" onclick={() => void reply("reply")}><Icon name="reply" size={14} />Reply</button>
        <button class="quiet" onclick={() => void reply("replyAll")}><Icon name="replyAll" size={14} />Reply all</button>
        <button class="quiet" onclick={() => void reply("forward")}><Icon name="forward" size={14} />Forward</button>
        <span class="sep" aria-hidden="true"></span>
        <button class="quiet" aria-pressed={flagged} onclick={() => void toggleFlag()}><Icon name="flag" size={14} />{flagged ? "Clear flag" : "Flag"}</button>
        <button class="quiet" onclick={() => void toggleRead()}><Icon name="unread" size={14} />{unread ? "Mark as read" : "Mark as unread"}</button>
        <button class="quiet" onclick={() => (confirmDelete = true)}><Icon name="trash" size={14} />Delete</button>
        <span class="sep" aria-hidden="true"></span>
        <button class="quiet" onclick={() => void print()}><Icon name="print" size={14} />Print</button>
        <button class="quiet" onclick={() => void saveAs()}><Icon name="import" size={14} />Save as…</button>
      </div>
      {#if notice}<p role="status" class="notice-line">{notice}</p>{/if}
      <div class="body">
        <Reader
          {bridge}
          {row}
          thread={[]}
          {message}
          loading={false}
          error={null}
          confirmDestroy={confirmDelete}
          {zoom}
          invitationCard={false}
          onreply={(mode) => void reply(mode)}
          onopened={() => undefined}
          onconfirm={() => void remove()}
          oncancel={() => (confirmDelete = false)}
          onattachment={attachment}
          onsaveall={(_id, indexes) => bridge!.saveAllAttachments(emailId, indexes)}
          onshowimages={(choice) => void showImages(choice)}
          ondragattachment={bridge.canDragOut ? (_id, index) => void act(() => bridge!.dragAttachment(emailId, index)) : undefined}
        />
      </div>
    {:else}
      <p class="loading">Loading the message…</p>
    {/if}
  </main>
</div>
<PrintView />

<style>
  .window {
    display: grid;
    grid-template-rows: var(--titlebar-h) minmax(0, 1fr);
    height: 100vh;
    background: var(--surface);
  }
  .titlebar {
    display: grid;
    place-items: center;
    padding: 0 7rem;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    background: var(--rail);
    border-bottom: 1px solid var(--line);
    color: var(--text-secondary);
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
    user-select: none;
    -webkit-user-select: none;
  }
  main {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--line);
    flex-wrap: wrap;
  }
  .tools button {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .sep {
    width: 1px;
    align-self: stretch;
    margin: 0 var(--space-2);
    background: var(--line);
  }
  .notice-line {
    margin: var(--space-2) var(--space-5) 0;
    color: var(--text-secondary);
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .problem,
  .loading {
    margin: var(--space-6);
  }
</style>
