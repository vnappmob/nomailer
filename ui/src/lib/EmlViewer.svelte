<script lang="ts">
  import { onMount } from "svelte";
  import type { CoreBridge, EmlFile, Message } from "../bridge";
  import { listedAttachments } from "./attachmentList";
  import { readingDate } from "./format";
  import Icon from "./Icon.svelte";
  import { printDocument } from "./print";
  import { messagePrintDocument } from "./printDoc";
  import Reader from "./Reader.svelte";
  import type { ImageChoice } from "./remoteImages";

  /**
   * A message file opened for reading (card p4-20): the reading pane's header
   * and frame over the main window, with nothing stored. Import into folder
   * is the only way into the mailbox. See "Viewer for an .eml" in
   * docs/06-design-system.md.
   */
  let {
    bridge,
    file,
    folders,
    folderId,
    accountName,
    epoch = 0,
    onclose,
    onnotice,
    onimported,
  }: {
    bridge: CoreBridge;
    file: EmlFile;
    /** The folders of the open account, in tree order. */
    folders: { id: number; name: string; depth: number }[];
    /** The folder the import offers first. */
    folderId: number | null;
    accountName: string;
    /** Changes when a setting of the rendering changes: the message is rendered again. */
    epoch?: number;
    onclose: () => void;
    /** A short result to show after the viewer's own work (saved, imported). */
    onnotice: (text: string) => void;
    /** A message was imported into this folder: the list may have a new message. */
    onimported: (mailboxId: number) => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let message = $state<Message>(file.message);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let importing = $state(false);
  // svelte-ignore state_referenced_locally
  let target = $state<number | null>(folderId ?? folders[0]?.id ?? null);
  let dialog: HTMLDivElement | undefined = $state();

  // The reader wants a row; a file has no list row.
  const row = $derived({
    id: 0,
    subject: message.subject,
    from: message.from,
    receivedAt: message.date,
    unread: false,
    flagged: false,
    preview: null,
  });

  onMount(() => dialog?.focus());

  const fail = (e: unknown) => (error = e instanceof Error ? e.message : String(e));

  async function attachment(_id: number, index: number, open: boolean): Promise<string | null> {
    try {
      const name = await bridge.saveEmlAttachment(file.token, index, open);
      if (name === null) return null;
      return open ? `Opened ${name}.` : `Saved ${name}.`;
    } catch (e) {
      return e instanceof Error ? e.message : String(e);
    }
  }

  /** "Show images" on this file (not remembered), or trusting its sender or domain (D52). */
  async function showImages(choice: ImageChoice) {
    try {
      const sender = message.from[0]?.email;
      if (choice === "sender" && sender) await bridge.allowImagesFrom(sender);
      if (choice === "domain" && message.trustDomain) await bridge.allowImagesFromDomain(message.trustDomain);
      imagesShown = choice === "message";
      message = await bridge.renderEml(file.token, imagesShown);
    } catch (e) {
      fail(e);
    }
  }

  /** "Show images" was chosen for this file; kept when it is rendered again. */
  let imagesShown = false;
  // svelte-ignore state_referenced_locally
  let seenEpoch = epoch;
  $effect(() => {
    if (epoch === seenEpoch) return;
    seenEpoch = epoch;
    bridge.renderEml(file.token, imagesShown).then((next) => (message = next), fail);
  });

  async function saveCopy() {
    error = null;
    try {
      const name = await bridge.saveEmlCopy(file.token);
      if (name) onnotice(`Saved ${name}.`);
    } catch (e) {
      fail(e);
    }
  }

  async function print() {
    error = null;
    try {
      await printDocument(
        bridge,
        messagePrintDocument({
          subject: message.subject,
          from: message.from,
          to: message.to,
          cc: message.cc,
          date: readingDate(message.date),
          attachments: listedAttachments(message.attachments, false).map((a) => a.name),
          html: message.html,
          text: message.text,
        }),
      );
    } catch (e) {
      fail(e);
    }
  }

  async function doImport() {
    if (target === null) return;
    busy = true;
    error = null;
    try {
      const result = await bridge.importEml(file.token, target);
      const where = folders.find((f) => f.id === target)?.name ?? "the folder";
      if (result.outcome === "paused") {
        error = result.message ?? "The import did not finish.";
        return;
      }
      onimported(target);
      onnotice(result.outcome === "exists" ? `${where} already has this message.` : `Imported into ${where}.`);
      close();
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  function close() {
    void bridge.closeEml(file.token).catch(() => undefined);
    onclose();
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (importing) {
        importing = false;
        // The group's buttons are gone; keep the focus in the viewer so the next Escape reaches it.
        dialog?.focus();
      } else close();
    }
  }
</script>

<div class="viewer" role="dialog" aria-modal="true" aria-label="Message file {file.name}" tabindex="-1" bind:this={dialog} onkeydown={keydown}>
  <div class="bar">
    <span class="note"><Icon name="info" size={14} />This message is a file and is not in your mailbox.</span>
    <span class="grow"></span>
    <button onclick={() => (importing = !importing)} aria-expanded={importing}>Import into folder…</button>
    <button onclick={() => void saveCopy()}>Save a copy</button>
    <button onclick={() => void print()}><Icon name="print" size={14} />Print</button>
    <button class="primary" onclick={close}>Close</button>
  </div>
  {#if importing}
    <div class="import" role="group" aria-label="Import into folder">
      <label>
        Import into
        <select bind:value={target} disabled={busy}>
          {#each folders as f (f.id)}
            <option value={f.id}>{"  ".repeat(f.depth)}{f.name}</option>
          {/each}
        </select>
      </label>
      <span class="muted">{accountName}</span>
      <button class="primary" disabled={busy || target === null} onclick={() => void doImport()}>{busy ? "Importing…" : "Import"}</button>
      <button disabled={busy} onclick={() => (importing = false)}>Cancel</button>
    </div>
  {/if}
  {#if error}
    <p role="alert" class="error problem">{error}</p>
  {/if}
  <div class="body">
    <Reader
      {bridge}
      {row}
      thread={[]}
      {message}
      loading={false}
      error={null}
      confirmDestroy={false}
      senderImages={false}
      readOnly
      onreply={() => undefined}
      onopened={() => undefined}
      onconfirm={() => undefined}
      oncancel={() => undefined}
      onattachment={attachment}
      officeFile={(index) => ({ kind: "eml", token: file.token, index })}
      onshowimages={(choice) => void showImages(choice)}
    />
  </div>
</div>

<style>
  .viewer {
    position: fixed;
    inset: var(--titlebar-h, 0) 0 var(--statusbar-h, 0) 0;
    z-index: 25;
    display: flex;
    flex-direction: column;
    background: var(--canvas);
    outline: none;
  }
  .bar,
  .import {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-5);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
    flex-wrap: wrap;
  }
  .note {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-secondary);
  }
  .grow {
    flex: 1;
  }
  .muted {
    color: var(--text-tertiary);
  }
  .problem {
    margin: var(--space-3) var(--space-5) 0;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
</style>
