<script lang="ts">
  /**
   * The attachment chips of the composer (card ux-96, screens
   * `cmp-attach-preview` and `cmp-attach-picture`). A click on a chip
   * previews the file in the shared attachment viewer (pictures, PDF, text;
   * other files are not previewed); the arrow opens a menu with Preview,
   * Remove and, for a PNG, JPEG, GIF or WebP picture, Show in message. The
   * parent owns the list and does the changes through the queue.
   */
  import type { CoreBridge, DraftAttachment } from "../bridge";
  import AttachmentPreview from "./AttachmentPreview.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";
  import { fileSize } from "./format";
  import { safeImageSrc } from "./safeImage";
  import { neighbour, previewKind } from "./preview";
  import { canShowInMessage } from "./composerExtras";
  import { finishPending, type Pending } from "./composerWindow";

  let {
    bridge,
    draftId,
    attachments,
    pending = $bindable(),
    thumbs,
    busy,
    onremove,
    onshow,
  }: {
    bridge: CoreBridge;
    draftId: number;
    attachments: DraftAttachment[];
    /** Files on their way in; a failed one is dismissed here. */
    pending: Pending[];
    /** Small pictures of the images added in this session, by file name (`data:` URLs). */
    thumbs: Record<string, string>;
    busy: boolean;
    onremove: (id: number) => void;
    /** Show in message: place the picture in the body and drop the attachment. */
    onshow: (file: DraftAttachment) => void;
  } = $props();

  let menu = $state<{ id: number; x: number; y: number } | null>(null);
  let previewing = $state<number | null>(null);

  const previewable = $derived(attachments.filter((f) => previewKind(f.name, f.contentType) !== null).map((f) => f.id));
  const shown = $derived(previewing === null ? null : (attachments.find((f) => f.id === previewing) ?? null));

  function items(file: DraftAttachment): MenuItem[] {
    const list: MenuItem[] = [];
    if (canShowInMessage(file.contentType, file.name)) {
      list.push({ label: "Show in message", icon: "image", checked: false, radio: true, onselect: () => { menu = null; onshow(file); } });
      list.push({ label: "Attach as file", icon: "attach", checked: true, radio: true, onselect: () => (menu = null) });
    }
    if (previewKind(file.name, file.contentType) !== null) {
      list.push({ label: "Preview", separator: list.length > 0, onselect: () => { menu = null; previewing = file.id; } });
    }
    list.push({ label: "Remove", separator: list.length === 0 ? false : previewKind(file.name, file.contentType) === null, onselect: () => { menu = null; onremove(file.id); } });
    return list;
  }

  const kindLabel = (name: string) => (name.split(".").pop() ?? "").slice(0, 4).toUpperCase();
  const isPicture = (f: DraftAttachment) => canShowInMessage(f.contentType, f.name);
</script>

{#if attachments.length > 0 || pending.length > 0}
  <ul class="attached" aria-label="Attachments">
    {#each attachments as file (file.id)}
      <li class:on={menu?.id === file.id || previewing === file.id}>
        <button
          class="open"
          type="button"
          disabled={busy}
          title={previewKind(file.name, file.contentType) !== null ? `Preview ${file.name}` : file.name}
          onclick={() => {
            if (previewKind(file.name, file.contentType) !== null) previewing = file.id;
          }}
        >
          {#if thumbs[file.name]}
            <img class="thumb" src={safeImageSrc(thumbs[file.name])} alt="" />
          {:else}
            <span class="badge" aria-hidden="true">{kindLabel(file.name)}</span>
          {/if}
          <span class="meta">
            <span class="file-name">{file.name}</span>
            <span class="muted">{fileSize(file.size)}{isPicture(file) ? " · attached as a file" : ""}</span>
          </span>
        </button>
        <button
          class="more"
          type="button"
          aria-label="More actions for {file.name}"
          aria-haspopup="menu"
          aria-expanded={menu?.id === file.id}
          disabled={busy}
          onclick={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            menu = menu?.id === file.id ? null : { id: file.id, x: box.left, y: box.top };
          }}><Icon name="chevronDown" size={14} /></button
        >
      </li>
    {/each}
    {#each pending as file (file.key)}
      <li class:failed={file.state === "failed"}>
        <span class="badge" aria-hidden="true">{kindLabel(file.name)}</span>
        <span class="meta">
          <span class="file-name">{file.name}</span>
          {#if file.state === "adding"}
            <span class="muted">Adding · {fileSize(file.size)}</span>
            <span class="bar" role="progressbar" aria-label="Adding {file.name}"><span class="fill"></span></span>
          {:else}
            <span class="error-text">{file.error}</span>
          {/if}
        </span>
        {#if file.state === "failed"}
          <button class="icon" aria-label="Dismiss" title="Dismiss" onclick={() => (pending = finishPending(pending, file.key))}><Icon name="close" /></button>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

{#if menu}
  {@const file = attachments.find((f) => f.id === menu?.id)}
  {#if file}
    <ContextMenu x={menu.x} y={Math.max(0, menu.y - 8 - 40 * items(file).length)} label="Attachment" items={items(file)} onclose={() => (menu = null)} />
  {/if}
{/if}

{#if shown}
  {@const file = shown}
  {@const prev = neighbour(previewable, file.id, -1)}
  {@const next = neighbour(previewable, file.id, 1)}
  {#key file.id}
    <AttachmentPreview
      name={file.name}
      contentType={file.contentType}
      size={file.size}
      load={() => bridge.draftAttachmentData(draftId, file.id)}
      onremove={() => {
        // Read before the viewer closes: `file` goes with it.
        const id = previewing;
        previewing = null;
        if (id !== null) onremove(id);
      }}
      onprev={prev === null ? undefined : () => (previewing = prev)}
      onnext={next === null ? undefined : () => (previewing = next)}
      onclose={() => (previewing = null)}
    />
  {/key}
{/if}

<style>
  .attached {
    list-style: none;
    margin: 0;
    padding: var(--space-3) var(--space-5);
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    font-size: var(--text-md);
    border-top: 1px solid var(--line);
  }
  .attached li {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    min-width: 12rem;
    max-width: 20rem;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .attached li.on {
    border-color: var(--accent);
  }
  .attached li.failed {
    border-color: var(--danger);
  }
  .open {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    background: transparent;
    box-shadow: none;
    text-align: left;
    min-height: 0;
  }
  .more,
  .attached .icon {
    min-height: 24px;
    min-width: 24px;
    padding: 0;
    border-color: transparent;
    background: transparent;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .file-name {
    font-weight: var(--weight-medium);
  }
  .error-text {
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .badge,
  .thumb {
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-sm);
  }
  .badge {
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: 10px;
    font-weight: var(--weight-strong);
  }
  .thumb {
    object-fit: cover;
    background: var(--surface-sunken);
  }
  .meta {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }
  .meta .file-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Indeterminate: the shell stores the image in one step, so there is no fraction to show. */
  .bar {
    display: block;
    height: 4px;
    margin-top: var(--space-1);
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .fill {
    display: block;
    width: 40%;
    height: 100%;
    background: var(--accent);
    animation: slide 1.1s ease-in-out infinite;
  }
  @keyframes slide {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(250%);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .fill {
      animation: none;
      width: 100%;
    }
  }
</style>
