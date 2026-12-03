<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { Editor } from "@tiptap/core";
  import type { Identity, ReplySignatureMode, SignatureState } from "../bridge";
  import Icon from "./Icon.svelte";
  import Segmented from "./Segmented.svelte";
  import { applyTextStyle, editorExtensions } from "./signature";
  import {
    FONT_SIZES,
    TEXT_COLOURS,
    dataUrl,
    decodeHtmlFile,
    imageTypeOf,
    importOutlookSignature,
    pictureProblem,
    pictureSizes,
    replyModeOf,
    replySignature,
    MAX_INLINE_IMAGE_BYTES,
    MAX_SIGNATURE_IMAGES_BYTES,
    type SignatureChange,
  } from "./signatureContent";

  let {
    identities,
    progress,
    legacyNewOnly = false,
    onsave,
    oncancel,
    ondismiss,
  }: {
    identities: Identity[];
    progress: SignatureState;
    /** The old setting "Add signature to: new messages only", for identities whose reply choice was never saved. */
    legacyNewOnly?: boolean;
    /** Saves the changed identities; the core sanitizes the HTML. */
    onsave: (changes: Map<number, SignatureChange>) => Promise<void>;
    oncancel: () => void;
    ondismiss: () => void;
  } = $props();

  type Tab = "new" | "reply";

  /** One identity's signatures as edited in this dialog. */
  interface Slot {
    html: string;
    mode: ReplySignatureMode;
    replyHtml: string;
  }

  let editorElement: HTMLDivElement | undefined = $state();
  let editor: Editor | null = null;
  let editorVersion = $state(0);
  // svelte-ignore state_referenced_locally
  let identityId = $state<number | null>(identities[0]?.id ?? null);
  let tab = $state<Tab>("new");
  /** Slots edited in this dialog, by identity id. */
  let slots = $state<Record<number, Slot>>({});
  let busy = $state(false);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let pictureInput = $state<HTMLInputElement | null>(null);
  let importInput = $state<HTMLInputElement | null>(null);
  let colourOpen = $state(false);

  function saved(id: number): Slot {
    const identity = identities.find((i) => i.id === id);
    return {
      html: identity?.htmlSignature ?? "",
      mode: replyModeOf(identity, legacyNewOnly),
      replyHtml: identity?.replySignature?.mode === "own" ? identity.replySignature.html : "",
    };
  }

  function slot(id: number | null): Slot | null {
    if (id === null) return null;
    slots[id] ??= saved(id);
    return slots[id];
  }

  /** The slot's HTML the editor shows, for the current identity and tab. */
  function shownHtml(): string {
    const s = slot(identityId);
    if (!s) return "";
    return tab === "new" ? s.html : s.replyHtml;
  }

  /** The editor's HTML without empty paragraphs at either end, which would only add blank lines to messages. */
  function currentHtml(): string {
    return !editor || editor.isEmpty ? "" : editor.getHTML().replace(/^(?:<p><\/p>)+|(?:<p><\/p>)+$/g, "");
  }

  /** Keeps what the editor holds in its slot, before anything else is shown. */
  function keep() {
    const s = slot(identityId);
    if (!s || !editor) return;
    if (tab === "new") s.html = currentHtml();
    else if (s.mode === "own") s.replyHtml = currentHtml();
  }

  function show() {
    editor?.commands.setContent(shownHtml(), { emitUpdate: false });
    error = null;
    note = null;
  }

  let editing = $derived.by(() => {
    void editorVersion;
    const s = identityId === null ? null : slots[identityId];
    return tab === "new" || (s?.mode ?? replyModeOf(identities.find((i) => i.id === identityId), legacyNewOnly)) === "own";
  });

  onMount(() => {
    if (!editorElement) return;
    editor = new Editor({
      element: editorElement,
      injectCSS: false,
      extensions: editorExtensions(),
      content: shownHtml(),
      onTransaction: () => {
        editorVersion += 1;
      },
    });
  });

  onDestroy(() => editor?.destroy());

  function choose(id: number) {
    if (!editor || id === identityId) return;
    keep();
    identityId = id;
    show();
  }

  function chooseTab(next: Tab) {
    if (next === tab) return;
    keep();
    tab = next;
    show();
  }

  function chooseMode(mode: ReplySignatureMode) {
    const s = slot(identityId);
    if (!s) return;
    keep();
    s.mode = mode;
    show();
    editorVersion += 1;
  }

  function active(name: string): boolean {
    void editorVersion;
    return editor?.isActive(name) ?? false;
  }

  function styleValue(name: "color" | "fontSize"): string | null {
    void editorVersion;
    const value = editor?.getAttributes("textStyle")[name];
    return typeof value === "string" ? value : null;
  }

  function setSize(value: string) {
    if (!editor) return;
    applyTextStyle(editor, { fontSize: value === "" ? null : value });
  }

  function setColour(value: string | null) {
    if (!editor) return;
    applyTextStyle(editor, { color: value });
    colourOpen = false;
  }

  // ---- links ----------------------------------------------------------------

  let linkInput = $state<string | null>(null);

  function startLink() {
    const current = editor?.getAttributes("link")["href"];
    linkInput = typeof current === "string" ? current : "https://";
  }

  function applyLink() {
    if (!editor || linkInput === null) return;
    const value = linkInput.trim();
    const chain = editor.chain().focus().extendMarkRange("link");
    if (value === "" || value === "https://") {
      chain.unsetLink().run();
    } else if (/^(https?:|mailto:)/i.test(value)) {
      chain.setLink({ href: value }).run();
    } else {
      error = "A link must start with https://, http:// or mailto:.";
      return;
    }
    error = null;
    linkInput = null;
  }

  // ---- pictures ---------------------------------------------------------------

  /** Inserts picture files at the cursor, each checked against the limits first. */
  async function insertPictures(files: File[]) {
    if (!editor) return;
    error = null;
    for (const file of files) {
      const type = imageTypeOf(file.name, file.type);
      const problem = pictureProblem(currentHtml(), type, file.size);
      if (problem) {
        error = problem;
        continue;
      }
      const src = dataUrl(type, new Uint8Array(await file.arrayBuffer()));
      const alt = file.name.replace(/\.[^.]*$/, "");
      editor.chain().focus().insertContent({ type: "image", attrs: { src, alt } }).run();
    }
  }

  function pasted(event: ClipboardEvent) {
    const files = Array.from(event.clipboardData?.items ?? [])
      .filter((i) => i.kind === "file" && i.type.startsWith("image/"))
      .map((i) => i.getAsFile())
      .filter((f): f is File => f !== null);
    if (files.length === 0) return;
    event.preventDefault();
    void insertPictures(files);
  }

  /** Imports an Outlook signature: the `.htm` file and the pictures of its `_files` folder. */
  async function importFiles(files: File[]) {
    if (!editor) return;
    error = null;
    note = null;
    const page = files.find((f) => /\.html?$/i.test(f.name));
    if (!page) {
      error = "Choose the signature's .htm file, together with the pictures from its _files folder.";
      return;
    }
    const pictures = new Map<string, string>();
    for (const file of files) {
      const type = imageTypeOf(file.name, file.type);
      if (file === page || pictureProblem("", type, 0) !== null) continue;
      pictures.set(file.name.toLowerCase(), dataUrl(type, new Uint8Array(await file.arrayBuffer())));
    }
    const result = importOutlookSignature(decodeHtmlFile(new Uint8Array(await page.arrayBuffer())), pictures);
    editor.commands.setContent(result.html, { emitUpdate: false });
    editor.commands.focus("end");
    const notes: string[] = [];
    if (result.missing > 0) {
      notes.push(
        `${result.missing} ${result.missing === 1 ? "picture was" : "pictures were"} not found; choose the pictures from the signature's _files folder together with the .htm file.`,
      );
    }
    if (result.remote > 0) {
      notes.push(`${result.remote} ${result.remote === 1 ? "picture" : "pictures"} from the web left out.`);
    }
    note = notes.length > 0 ? notes.join(" ") : "Signature imported. Check it, then choose OK to save it.";
    const sizes = pictureSizes(currentHtml());
    if (sizes.reduce((a, b) => a + b, 0) > MAX_SIGNATURE_IMAGES_BYTES || sizes.some((s) => s > MAX_INLINE_IMAGE_BYTES)) {
      error = pictureProblem(currentHtml(), "image/png", Number.MAX_SAFE_INTEGER);
    }
  }

  // ---- saving -----------------------------------------------------------------

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    keep();
    const changes = new Map<number, SignatureChange>();
    for (const [key, s] of Object.entries(slots)) {
      const id = Number(key);
      const before = saved(id);
      const replyChanged = s.mode !== before.mode || (s.mode === "own" && s.replyHtml !== before.replyHtml);
      if (s.html !== before.html || replyChanged) {
        changes.set(id, { html: s.html, reply: replySignature(s.mode, s.replyHtml) });
      }
    }
    error = null;
    busy = true;
    try {
      await onsave(changes);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      busy = false;
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    if (colourOpen) {
      colourOpen = false;
      return;
    }
    oncancel();
  }

  function label(i: Identity): string {
    return i.name && i.name !== i.email ? `${i.name} <${i.email}>` : i.email;
  }

  let replyMode = $derived.by(() => {
    void editorVersion;
    return identityId === null ? "same" : (slots[identityId]?.mode ?? replyModeOf(identities.find((i) => i.id === identityId), legacyNewOnly));
  });
</script>

<svelte:window onkeydown={keydown} />

<div class="backdrop" role="dialog" aria-modal="true" aria-label="Signatures">
  <form class="dialog dlg-l" onsubmit={submit}>
    <h2>Signatures</h2>
    {#if progress.error}
      <p role="alert" class="error">
        The last change was not made: {progress.error} The signatures shown are the server's.
        <button type="button" class="link" onclick={ondismiss}>Dismiss</button>
      </p>
    {/if}
    {#if progress.pending.length > 0}
      <p class="hint">A change is waiting to be sent to the server.</p>
    {/if}
    {#if identities.length === 0}
      <p class="hint">This account has no sending address yet. Sync the account first.</p>
    {:else}
      <label>
        Signature for
        <select value={identityId} onchange={(e) => choose(Number(e.currentTarget.value))}>
          {#each identities as identity (identity.id)}
            <option value={identity.id}>{label(identity)}</option>
          {/each}
        </select>
      </label>
      <Segmented
        label="Which signature"
        value={tab}
        options={[
          { value: "new", label: "For new messages" },
          { value: "reply", label: "For replies and forwards" },
        ]}
        onchange={chooseTab}
      />
      {#if tab === "reply"}
        <label>
          Replies and forwards get
          <select value={replyMode} onchange={(e) => chooseMode(e.currentTarget.value as ReplySignatureMode)}>
            <option value="same">Same as new messages</option>
            <option value="none">No signature</option>
            <option value="own">Its own signature</option>
          </select>
        </label>
      {/if}
    {/if}
    <div class="editing" class:hidden={identities.length === 0 || !editing}>
      <!-- Buttons keep the editor's focus and selection; the link field may take it. -->
      <div
        class="toolbar"
        role="toolbar"
        aria-label="Formatting"
        tabindex="-1"
        onmousedown={(e) => {
          if (e.target instanceof HTMLElement && e.target.closest("button")) e.preventDefault();
        }}
      >
        <select class="size" aria-label="Font size" title="Font size" value={styleValue("fontSize") ?? ""} onchange={(e) => setSize(e.currentTarget.value)}>
          {#each FONT_SIZES as size (size.label)}
            <option value={size.value ?? ""}>{size.label}</option>
          {/each}
        </select>
        <span class="tool-sep" aria-hidden="true"></span>
        <button type="button" class:on={active("bold")} aria-pressed={active("bold")} title="Bold" aria-label="Bold" onclick={() => editor?.chain().focus().toggleBold().run()}><b>B</b></button>
        <button type="button" class:on={active("italic")} aria-pressed={active("italic")} title="Italic" aria-label="Italic" onclick={() => editor?.chain().focus().toggleItalic().run()}><i>I</i></button>
        <button type="button" class:on={active("underline")} aria-pressed={active("underline")} title="Underline" aria-label="Underline" onclick={() => editor?.chain().focus().toggleUnderline().run()}><u>U</u></button>
        <span class="tool-sep" aria-hidden="true"></span>
        <span class="colour-wrap">
          <button
            type="button"
            title="Text colour"
            aria-label="Text colour"
            aria-haspopup="true"
            aria-expanded={colourOpen}
            onclick={() => (colourOpen = !colourOpen)}
          >
            <span class="swatch current" class:auto={!styleValue("color")} style:background={styleValue("color") ?? undefined}></span>
          </button>
          {#if colourOpen}
            <div class="colours" role="group" aria-label="Text colours">
              <button type="button" class="automatic" onclick={() => setColour(null)}>Automatic</button>
              <div class="grid">
                {#each TEXT_COLOURS as colour (colour.value)}
                  <button type="button" class="swatch-button" title={colour.name} aria-label={colour.name} onclick={() => setColour(colour.value)}>
                    <span class="swatch" style:background={colour.value}></span>
                  </button>
                {/each}
              </div>
              <label class="more">
                More colours…
                <input type="color" aria-label="More colours" onchange={(e) => setColour(e.currentTarget.value)} />
              </label>
            </div>
          {/if}
        </span>
        <button type="button" class:on={active("link")} aria-pressed={active("link")} title="Link" aria-label="Link" onclick={startLink}><Icon name="link" /></button>
        {#if linkInput !== null}
          <input
            class="link-input"
            aria-label="Link address"
            bind:value={linkInput}
            onkeydown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                e.stopPropagation();
                applyLink();
              } else if (e.key === "Escape") {
                e.stopPropagation();
                linkInput = null;
              }
            }}
          />
          <button type="button" onclick={applyLink}>Apply</button>
        {/if}
        <span class="tool-sep" aria-hidden="true"></span>
        <button type="button" title="Insert a picture" aria-label="Insert a picture" onclick={() => pictureInput?.click()}><Icon name="image" /> Picture</button>
        <button type="button" title="Import an Outlook signature (.htm file and its pictures)" aria-label="Import an Outlook signature" onclick={() => importInput?.click()}><Icon name="import" /> Import…</button>
        <input
          bind:this={pictureInput}
          class="hidden"
          type="file"
          accept="image/png,image/jpeg,image/gif,image/webp"
          multiple
          tabindex="-1"
          aria-hidden="true"
          data-testid="signature-picture-input"
          onchange={(e) => {
            const files = Array.from(e.currentTarget.files ?? []);
            e.currentTarget.value = "";
            void insertPictures(files);
          }}
        />
        <input
          bind:this={importInput}
          class="hidden"
          type="file"
          accept=".htm,.html,image/png,image/jpeg,image/gif,image/webp"
          multiple
          tabindex="-1"
          aria-hidden="true"
          data-testid="signature-import-input"
          onchange={(e) => {
            const files = Array.from(e.currentTarget.files ?? []);
            e.currentTarget.value = "";
            void importFiles(files);
          }}
        />
      </div>
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="editor" bind:this={editorElement} aria-label="Signature text" onpastecapture={pasted}></div>
    </div>
    {#if note}
      <p class="hint" role="status">{note}</p>
    {/if}
    {#if identities.length > 0}
      <p class="hint">
        {tab === "new"
          ? "The signature for new messages is stored on the server with the sending address, so other programs can use it; its pictures stay on this computer."
          : "The signature for replies and forwards stays on this computer."}
      </p>
    {/if}
    {#if error}
      <p role="alert" class="error">{error}</p>
    {/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit" disabled={busy}>{busy ? "Saving…" : "OK"}</button>
    </div>
  </form>
</div>

<style>
  .dialog {
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  h2 {
    margin: 0;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  .editing {
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    overflow: visible;
  }
  .hidden {
    display: none;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--line);
    background: var(--surface-sunken);
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
    flex-wrap: wrap;
  }
  .toolbar button {
    min-height: 28px;
    min-width: 28px;
    padding: 0 var(--space-3);
    border-color: transparent;
    background: transparent;
    box-shadow: none;
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .toolbar button:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }
  .toolbar button.on {
    background: var(--surface-selected);
    color: var(--text);
  }
  .toolbar .size {
    width: 7.5rem;
  }
  .tool-sep {
    width: 1px;
    height: 16px;
    margin: 0 var(--space-2);
    background: var(--line-strong);
  }
  .link-input {
    font: inherit;
    min-width: 12rem;
  }
  .colour-wrap {
    position: relative;
  }
  .swatch {
    display: inline-block;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--line-strong);
  }
  .swatch.current {
    width: 14px;
    height: 14px;
  }
  .swatch.auto {
    background: var(--text);
  }
  .colours {
    position: absolute;
    top: calc(100% + var(--space-2));
    left: 0;
    z-index: 10;
    padding: var(--space-3);
    background: var(--surface-raised);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 12rem;
  }
  .colours .grid {
    display: grid;
    grid-template-columns: repeat(6, auto);
    gap: var(--space-1);
  }
  .colours .swatch-button {
    padding: var(--space-1);
    min-width: 0;
    min-height: 0;
  }
  .colours .automatic {
    justify-content: flex-start;
  }
  .colours .more {
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    font-size: var(--text-sm);
  }
  .colours .more input {
    width: 32px;
    height: 24px;
    padding: 0;
    border: none;
  }
  .editor {
    background: var(--surface);
    padding: var(--space-3) var(--space-4);
    min-height: 8rem;
    cursor: text;
    border-radius: 0 0 var(--radius-sm) var(--radius-sm);
  }
  .editor :global(.ProseMirror) {
    min-height: 7rem;
    outline: none;
    white-space: pre-wrap;
    word-wrap: break-word;
  }
  .editor :global(.ProseMirror p) {
    margin: 0 0 0.6em;
  }
  .editor :global(.ProseMirror img) {
    max-width: 100%;
    height: auto;
    vertical-align: middle;
  }
  .editor :global(.ProseMirror img.ProseMirror-selectednode) {
    outline: 2px solid var(--accent);
  }
  .editor :global(.ProseMirror-hideselection *::selection) {
    background: transparent;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .error {
    margin: 0;
    font-size: var(--text-md);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-4));
  }
</style>
