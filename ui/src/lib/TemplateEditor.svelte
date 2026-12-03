<script lang="ts">
  /**
   * The sheet that creates or edits a template or a quick text (card ux-57,
   * D62): the name, for a template the subject and recipients, for a quick
   * text the trigger, and the text in the composer's editor. The core
   * sanitizes the HTML again on save and says what is wrong with the input.
   */
  import { onDestroy, onMount } from "svelte";
  import { Editor } from "@tiptap/core";
  import type { Template, TemplateInput, TemplateKind } from "../bridge";
  import Icon from "./Icon.svelte";
  import { applyTextStyle, editorExtensions } from "./signature";
  import { FONT_SIZES, dataUrl, imageTypeOf, pictureProblem } from "./signatureContent";

  let {
    kind,
    existing = null,
    error = null,
    onsave,
    oncancel,
  }: {
    kind: TemplateKind;
    /** The item being edited; null for a new one. */
    existing?: Template | null;
    /** Why the last save was refused. */
    error?: string | null;
    onsave: (input: TemplateInput) => Promise<void>;
    oncancel: () => void;
  } = $props();

  const quick = $derived(kind === "quick-text");
  // svelte-ignore state_referenced_locally
  let name = $state(existing?.name ?? "");
  // svelte-ignore state_referenced_locally
  let subject = $state(existing?.subject ?? "");
  // svelte-ignore state_referenced_locally
  let to = $state(existing?.to ?? "");
  // svelte-ignore state_referenced_locally
  let cc = $state(existing?.cc ?? "");
  // svelte-ignore state_referenced_locally
  let bcc = $state(existing?.bcc ?? "");
  // svelte-ignore state_referenced_locally
  let trigger = $state(existing?.trigger ?? "");
  let busy = $state(false);
  let problem = $state<string | null>(null);
  let editorElement: HTMLDivElement | undefined = $state();
  let editor: Editor | null = null;
  let editorVersion = $state(0);
  let pictureInput: HTMLInputElement | undefined = $state();
  let linkInput = $state<string | null>(null);

  onMount(() => {
    if (!editorElement) return;
    editor = new Editor({
      element: editorElement,
      injectCSS: false,
      extensions: editorExtensions(),
      content: existing?.html ?? "",
      onTransaction: () => {
        editorVersion += 1;
      },
    });
    (document.getElementById("template-name") as HTMLInputElement | null)?.focus();
  });

  onDestroy(() => editor?.destroy());

  function currentHtml(): string {
    return !editor || editor.isEmpty ? "" : editor.getHTML().replace(/^(?:<p><\/p>)+|(?:<p><\/p>)+$/g, "");
  }

  function active(markName: string): boolean {
    void editorVersion;
    return editor?.isActive(markName) ?? false;
  }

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
      problem = "A link must start with https://, http:// or mailto:.";
      return;
    }
    problem = null;
    linkInput = null;
  }

  async function insertPictures(files: File[]) {
    if (!editor) return;
    problem = null;
    for (const file of files) {
      const type = imageTypeOf(file.name, file.type);
      const why = pictureProblem(currentHtml(), type, file.size);
      if (why) {
        problem = why;
        continue;
      }
      const src = dataUrl(type, new Uint8Array(await file.arrayBuffer()));
      editor.chain().focus().insertContent({ type: "image", attrs: { src, alt: file.name.replace(/\.[^.]*$/, "") } }).run();
    }
  }

  async function submit(event: Event) {
    event.preventDefault();
    busy = true;
    problem = null;
    try {
      await onsave({
        kind,
        name,
        subject: quick ? "" : subject,
        html: currentHtml(),
        to: quick ? "" : to,
        cc: quick ? "" : cc,
        bcc: quick ? "" : bcc,
        trigger: quick && trigger.trim() !== "" ? trigger.trim() : null,
      });
    } catch (e) {
      problem = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:window onkeydown={(e) => {
  if (e.key === "Escape" && linkInput === null) {
    e.stopPropagation();
    oncancel();
  }
}} />

<div class="backdrop" role="dialog" aria-modal="true" aria-label={quick ? "Quick text" : "Template"}>
  <form class="dialog dlg-l" onsubmit={submit}>
    <h2>{existing ? "Edit" : "New"} {quick ? "quick text" : "template"}</h2>
    <label>
      Name
      <input id="template-name" bind:value={name} maxlength="100" placeholder={quick ? "For example: Thanks" : "For example: Weekly status"} />
    </label>
    {#if quick}
      <label>
        Trigger (optional)
        <input bind:value={trigger} maxlength="20" placeholder=";thanks" spellcheck="false" autocomplete="off" />
        <span class="hint">Type the trigger and a space in a message to insert this text. No spaces; at most 20 characters.</span>
      </label>
    {:else}
      <label>
        Subject
        <input bind:value={subject} />
      </label>
      <label>
        To
        <input bind:value={to} spellcheck="false" placeholder="Optional" />
      </label>
      <div class="pair">
        <label>
          Cc
          <input bind:value={cc} spellcheck="false" />
        </label>
        <label>
          Bcc
          <input bind:value={bcc} spellcheck="false" />
        </label>
      </div>
    {/if}
    <div class="editing">
      <div
        class="toolbar"
        role="toolbar"
        aria-label="Formatting"
        tabindex="-1"
        onmousedown={(e) => {
          if (e.target instanceof HTMLElement && e.target.closest("button")) e.preventDefault();
        }}
      >
        <select class="size" aria-label="Font size" title="Font size" onchange={(e) => editor && applyTextStyle(editor, { fontSize: e.currentTarget.value === "" ? null : e.currentTarget.value })}>
          {#each FONT_SIZES as size (size.label)}
            <option value={size.value ?? ""}>{size.label}</option>
          {/each}
        </select>
        <span class="tool-sep" aria-hidden="true"></span>
        <button type="button" class:on={active("bold")} aria-pressed={active("bold")} title="Bold" aria-label="Bold" onclick={() => editor?.chain().focus().toggleBold().run()}><b>B</b></button>
        <button type="button" class:on={active("italic")} aria-pressed={active("italic")} title="Italic" aria-label="Italic" onclick={() => editor?.chain().focus().toggleItalic().run()}><i>I</i></button>
        <button type="button" class:on={active("underline")} aria-pressed={active("underline")} title="Underline" aria-label="Underline" onclick={() => editor?.chain().focus().toggleUnderline().run()}><u>U</u></button>
        <button type="button" class:on={active("bulletList")} aria-pressed={active("bulletList")} title="Bulleted list" aria-label="Bulleted list" onclick={() => editor?.chain().focus().toggleBulletList().run()}><Icon name="bulletList" /></button>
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
        <button type="button" title="Insert a picture" aria-label="Insert a picture" onclick={() => pictureInput?.click()}><Icon name="image" /> Picture</button>
        <input
          bind:this={pictureInput}
          class="hidden"
          type="file"
          accept="image/png,image/jpeg,image/gif,image/webp"
          multiple
          tabindex="-1"
          aria-hidden="true"
          data-testid="template-picture-input"
          onchange={(e) => {
            const files = Array.from(e.currentTarget.files ?? []);
            e.currentTarget.value = "";
            void insertPictures(files);
          }}
        />
      </div>
      <div class="editor" bind:this={editorElement} aria-label={quick ? "Quick text" : "Template text"}></div>
    </div>
    {#if problem ?? error}
      <p role="alert" class="error">{problem ?? error}</p>
    {/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit" disabled={busy || name.trim() === ""}>{busy ? "Saving…" : "Save"}</button>
    </div>
  </form>
</div>

<style>
  .dialog {
    max-height: 92vh;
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
  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-4);
  }
  .editing {
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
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
  .editor {
    background: var(--surface);
    padding: var(--space-3) var(--space-4);
    min-height: 9rem;
    cursor: text;
    border-radius: 0 0 var(--radius-sm) var(--radius-sm);
  }
  .editor :global(.ProseMirror) {
    min-height: 8rem;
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
  .hint {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .error {
    margin: 0;
    font-size: var(--text-md);
  }
  .buttons {
    margin-top: calc(var(--dlg-foot-gap) - var(--space-4));
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
  }
</style>
