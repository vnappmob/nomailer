<script lang="ts">
  import type { Attachment, CoreBridge, OfficeFile, SaveAllResult } from "../bridge";
  import AttachmentPreview from "./AttachmentPreview.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import { grouped } from "./contextMenus";
  import Icon from "./Icon.svelte";
  import { bodyPictureCount, bodyPictureToggle, canSaveAll, listedAttachments, saveAllNotice, savingAllText } from "./attachmentList";
  import { fileKind, fileSize } from "./format";
  import OfficeNoApp from "./OfficeNoApp.svelte";
  import { needsNoAppDialog, officeSupport, officeWays, openOffice } from "./officeFiles";
  import { neighbour, previewKind } from "./preview";

  /**
   * The attachment row of one message (cards p4-18, p4-22, ux-26): chips with
   * an Open/Save menu, "Save all…", the pictures the body shows, a status
   * line, and the preview. Shared by the reading pane and each open message
   * of a conversation. State belongs to one message: the parent keys the bar
   * by message id.
   */
  let {
    bridge,
    emailId,
    attachments,
    readOnly = false,
    onattachment,
    onsaveall,
    ondrag,
    officeFile = (index) => ({ kind: "message", emailId, index }),
  }: {
    bridge: CoreBridge;
    /** The message the files belong to, for the preview's bytes. */
    emailId: number;
    attachments: Attachment[];
    /** A message file or a read-only view: no preview (card p4-20). */
    readOnly?: boolean;
    /** Saves or opens an attachment; resolves to a short status text. */
    onattachment: (index: number, open: boolean) => Promise<string | null>;
    /** Saves the attachments with these indexes into one folder (card ux-26); no "Save all…" without it. */
    onsaveall?: (indexes: number[]) => Promise<SaveAllResult | null>;
    /** Starts dragging an attachment out of the window as a file (desktop only). */
    ondrag?: (index: number) => void;
    /** How the shell names a file for a window that shows it (card ux-142); a stored message's unless given. */
    officeFile?: (index: number) => OfficeFile;
  } = $props();

  let status = $state<string | null>(null);
  let busy = $state(false);
  /** The Open/Save menu of an attachment chip. */
  let fileMenu = $state<{ index: number; x: number; y: number } | null>(null);
  /** The attachment shown in the preview (card p4-22). */
  let previewing = $state<number | null>(null);
  /** The file no app of the computer can open (card ux-142). */
  let noApp = $state<Attachment | null>(null);
  /** Pictures the body shows are listed only when asked for (p4-18). */
  let showBodyPictures = $state(false);

  let files = $derived(listedAttachments(attachments, showBodyPictures));
  let pictureToggle = $derived(bodyPictureToggle(bodyPictureCount(attachments), showBodyPictures));
  /** Attachments the viewer can show, in order, for its arrow keys. */
  let previewable = $derived(files.filter((f) => previewKind(f.name, f.contentType) !== null).map((f) => f.index));
  let previewFile = $derived(previewing === null ? null : (attachments.find((f) => f.index === previewing) ?? null));

  /** The items of an attachment's menu; `index` is captured, since the menu closes before an item runs. */
  function fileItems(index: number) {
    const name = files.find((f) => f.index === index)?.name ?? "";
    const ways = officeWays(bridge, name);
    return grouped(
      [
        !readOnly && previewable.includes(index) && { label: "Preview", onselect: () => { fileMenu = null; previewing = index; } },
        { label: "Open", onselect: () => { fileMenu = null; void openFile(index); } },
        ways !== null && { label: ways.other, onselect: () => { fileMenu = null; void (ways.here ? handle(index, true) : showFile(index)); } },
      ],
      [
        { label: "Save…", onselect: () => { fileMenu = null; void handle(index, false); } },
        !!onsaveall && canSaveAll(files) && { label: "Save all…", onselect: () => { fileMenu = null; void saveAll(); } },
      ],
    );
  }

  async function handle(index: number, open: boolean) {
    busy = true;
    status = await onattachment(index, open);
    busy = false;
    const file = attachments.find((f) => f.index === index);
    if (open && file && needsNoAppDialog(file.name, status)) {
      status = null;
      noApp = file;
    }
  }

  /** Shows an Office file in its own window. */
  async function showFile(index: number) {
    const name = attachments.find((f) => f.index === index)?.name ?? "";
    status = await openOffice(bridge, officeFile(index), name);
  }

  /** A click on a chip, and Open: an Office file the way Settings says, any other with the system's app. */
  const openFile = (index: number) =>
    officeWays(bridge, attachments.find((f) => f.index === index)?.name ?? "")?.here ? showFile(index) : handle(index, true);

  /** Saves every chip shown into one folder (card ux-26). */
  async function saveAll() {
    if (!onsaveall) return;
    const indexes = files.map((f) => f.index);
    busy = true;
    status = savingAllText(indexes.length);
    try {
      const result = await onsaveall(indexes);
      status = result === null ? null : saveAllNotice(result, indexes.length);
    } catch (e) {
      status = e instanceof Error ? e.message : String(e);
    }
    busy = false;
  }
</script>

{#if files.length > 0 || pictureToggle}
  <ul class="attachments" aria-label="Attachments">
    {#each files as file (file.index)}
      {@const kind = fileKind(file.name, file.contentType)}
      <li
        class="chip"
        draggable={ondrag ? "true" : undefined}
        ondragstart={(e) => {
          if (!ondrag) return;
          // A page cannot start a file drag; the shell does it.
          e.preventDefault();
          ondrag(file.index);
        }}
      >
        <button
          class="open"
          disabled={busy}
          title="Open {file.name}"
          onclick={() => void openFile(file.index)}
        >
          <span class="kind tint-{kind.tint}" aria-hidden="true">{kind.label}</span>
          <span class="file">
            <span class="file-name">{file.name}</span>
            <span class="file-size">{fileSize(file.size)}{file.inline ? ", inline" : ""}</span>
          </span>
        </button>
        <button
          class="more"
          disabled={busy}
          aria-label="More actions for {file.name}"
          aria-haspopup="menu"
          onclick={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            fileMenu = { index: file.index, x: box.left, y: box.bottom };
          }}><Icon name="chevronDown" size={14} /></button
        >
      </li>
    {/each}
    {#if onsaveall && canSaveAll(files)}
      <li class="pictures-toggle">
        <button class="quiet" disabled={busy} onclick={() => void saveAll()}>
          <Icon name="import" size={14} />Save all…
        </button>
      </li>
    {/if}
    {#if pictureToggle}
      <li class="pictures-toggle">
        <button class="quiet" aria-pressed={showBodyPictures} onclick={() => (showBodyPictures = !showBodyPictures)}>
          <Icon name="image" size={14} />{pictureToggle}
        </button>
      </li>
    {/if}
  </ul>
  {#if status}
    <p class="file-status" role="status">{status}</p>
  {/if}
{/if}

{#if fileMenu}
  <ContextMenu x={fileMenu.x} y={fileMenu.y} label="Attachment" items={fileItems(fileMenu.index)} onclose={() => (fileMenu = null)} />
{/if}

{#if noApp}
  {@const file = noApp}
  <OfficeNoApp
    name={file.name}
    onopenhere={bridge.showsOfficeFiles && officeSupport(file.name) === "shown" ? () => { void showFile(file.index); noApp = null; } : undefined}
    onsave={() => { void handle(file.index, false); noApp = null; }}
    onclose={() => (noApp = null)}
  />
{/if}

{#if previewFile}
  {@const file = previewFile}
  {@const prev = neighbour(previewable, file.index, -1)}
  {@const next = neighbour(previewable, file.index, 1)}
  {#key file.index}
    <AttachmentPreview
      name={file.name}
      contentType={file.contentType}
      size={file.size}
      load={() => bridge.attachmentData(emailId, file.index)}
      onopen={() => void handle(file.index, true)}
      onsave={() => void handle(file.index, false)}
      onprev={prev === null ? undefined : () => (previewing = prev)}
      onnext={next === null ? undefined : () => (previewing = next)}
      onclose={() => (previewing = null)}
    />
  {/key}
{/if}

<style>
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
  .attachments {
    list-style: none;
    margin: var(--space-4) 0 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    font-size: var(--text-md);
  }
  .chip {
    display: flex;
    align-items: stretch;
    max-width: 100%;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-1);
    overflow: hidden;
  }
  .chip button {
    border: 0;
    border-radius: 0;
    background: none;
    box-shadow: none;
  }
  .chip button:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .open {
    gap: var(--space-3);
    min-width: 0;
    padding: var(--space-2) var(--space-3) var(--space-2) var(--space-2);
    text-align: left;
  }
  .more {
    padding: 0 var(--space-3);
    border-left: 1px solid var(--line) !important;
    color: var(--text-secondary);
  }
  .kind {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    flex-shrink: 0;
    border-radius: var(--radius-sm);
    font-size: 10px;
    font-weight: var(--weight-strong);
    letter-spacing: 0.02em;
  }
  .file {
    display: grid;
    min-width: 0;
  }
  .file-name {
    font-weight: var(--weight-medium);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 16rem;
  }
  .file-size {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
  }
  .pictures-toggle {
    display: flex;
    align-items: center;
  }
  .pictures-toggle button {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .file-status {
    margin: var(--space-2) 0 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
</style>
