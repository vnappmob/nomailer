<script lang="ts">
  /**
   * The formatting toolbar of the composer (cards ux-94 and ux-99, D93, D94):
   * one row that never wraps, with groups that do not fit moved into More.
   * Everything that is the app's, pictures, templates, signatures, emoji, the
   * format painter and the link dialog, comes in as callbacks and snippets;
   * the buttons keep the editor's focus and selection.
   */
  import type { Editor } from "@tiptap/core";
  import type { Snippet } from "svelte";
  import { clearFormatting } from "./composerKeys.ts";
  import {
    FONT_FAMILIES,
    fontLabel,
    HIGHLIGHT_COLOURS,
    HIGHLIGHT_INITIAL,
    sizeOptions,
    sizeStyle,
    sizeValue,
    TEXT_COLOURS,
    TEXT_COLOUR_INITIAL,
    type Alignment,
  } from "./composerFormat.ts";
  import { applyTextStyle } from "./extensions.ts";
  import { foldedGroups, moreSections, TOOLBAR, type MoreItem } from "./toolbarFit.ts";
  import type { EditorMenuItem, ToolbarHost } from "./types.ts";
  import { SHADING_COLOURS } from "./tableGrid.ts";
  import {
    applyTableSettings,
    canMerge,
    contentWidth,
    distributeColumns,
    mergeSelectedCells,
    setCellShading,
    setTableBorders,
    splitCurrentCell,
    splitDefaults,
    tableSettings,
    type TableSettings,
  } from "./tables.ts";
  import SplitCellDialog from "./SplitCellDialog.svelte";
  import TablePropertiesDialog from "./TablePropertiesDialog.svelte";

  let {
    editor,
    version,
    host,
    defaultFont,
    defaultSize,
    systemFontStack,
    insertDisabled,
    painterOn,
    onlink,
    onpainter,
    onemoji,
    ontemplate,
    onsignature,
    onfind,
    onwordcount,
    plain = false,
    onplaintext,
    picture,
    insert,
    insertMenus,
  }: {
    editor: Editor | null;
    /** Bumped on every editor transaction, so the buttons' states are read again. */
    version: number;
    host: ToolbarHost;
    /** The font text with none of its own shows, or null for the system font (card ux-93). */
    defaultFont: string | null;
    /** The size, in points, of text with none of its own. */
    defaultSize: number;
    /** The system font list "System font" writes under another default font. */
    systemFontStack: string;
    /** Picture, template, quick text and signature are off while the message is being saved or sent. */
    insertDisabled: boolean;
    /** The format painter is on. */
    painterOn: boolean;
    /** Insert link or Edit link. */
    onlink: () => void;
    onpainter: () => void;
    onemoji: () => void;
    ontemplate: (kind: "template" | "quick-text") => void;
    /** Opens the Signature menu (also from More). */
    onsignature: () => void;
    /** Find (false) or Replace (true), card ux-97. */
    onfind: (replace: boolean) => void;
    /** Opens Word count (card ux-97). */
    onwordcount: () => void;
    /** The body is plain text: the compact bar of screen `cmpx-plain-text` (card ux-97). */
    plain?: boolean;
    /** Switch to plain text (true, after a confirmation the app shows) or to HTML (false). */
    onplaintext: (on: boolean) => void;
    /** The picture button and its file input. */
    picture: Snippet;
    /** The Template, Quick text and Signature buttons, with their menus; hidden when they moved into More. */
    insert: Snippet;
    /** The menus those buttons opened, drawn in More's place while the buttons are folded. */
    insertMenus: Snippet<[folded: boolean]>;
  } = $props();

  const Icon = $derived(host.Icon);
  const ColourPicker = $derived(host.ColourPicker);
  const MOD = $derived(host.mac ? "Cmd" : "Ctrl");

  let toolbarElement: HTMLDivElement | undefined = $state();
  /** The toolbar's width, padding included; very wide until it is measured. */
  let toolbarWidth = $state(10_000);
  /** Groups moved into More because the toolbar is too narrow. */
  const folded = $derived(foldedGroups(toolbarWidth, inTable()));
  const TOOLBAR_VARS = `--tb-pad: ${TOOLBAR.padding}px; --tb-gap: ${TOOLBAR.gap}px; --tb-btn: ${TOOLBAR.button}px; --tb-wide: ${TOOLBAR.wide}px; --tb-sep: ${TOOLBAR.sep}px; --tb-styles: ${TOOLBAR.styles}px; --tb-font: ${TOOLBAR.font}px; --tb-size: ${TOOLBAR.size}px`;

  $effect(() => {
    const el = toolbarElement;
    if (!el) return;
    const measure = () => (toolbarWidth = el.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  });

  function active(name: string): boolean {
    void version;
    return editor?.isActive(name) ?? false;
  }

  /** A style of the text at the cursor. */
  function styleValue(key: "color" | "fontSize" | "fontFamily" | "backgroundColor"): string | null {
    void version;
    const value = editor?.getAttributes("textStyle")[key];
    return typeof value === "string" && value !== "" ? value : null;
  }

  /** The font the toolbar shows at the cursor; text with none of its own shows the default (card ux-93). */
  function fontSelectValue(): string {
    const own = styleValue("fontFamily");
    if (own === systemFontStack) return "";
    return fontLabel(own) ?? defaultFont ?? "";
  }

  /** "System font" removes the font, or, under another default, writes the system font list. */
  function systemFontChoice(): string | null {
    return defaultFont ? systemFontStack : null;
  }

  function setStyle(change: Parameters<typeof applyTextStyle>[1]) {
    if (editor) applyTextStyle(editor, change);
  }

  function aligned(align: Alignment): boolean {
    void version;
    if (!editor) return false;
    const current = editor.getAttributes("paragraph")["textAlign"] ?? editor.getAttributes("heading")["textAlign"] ?? null;
    return current === align || (align === "left" && current === null);
  }

  function canHistory(which: "undo" | "redo"): boolean {
    void version;
    return editor?.can()[which]() ?? false;
  }

  function inTable(): boolean {
    void version;
    return editor?.isActive("table") ?? false;
  }

  /** Runs a menu's command after closing the menu, with the editor focused again. */
  function pick(run: () => void): () => void {
    return () => {
      host.closeMenu();
      run();
    };
  }

  type ParagraphStyle = "normal" | "h1" | "h2" | "h3" | "quote";
  const STYLES: ReadonlyArray<{ id: ParagraphStyle; label: string }> = [
    { id: "normal", label: "Normal" },
    { id: "h1", label: "Heading 1" },
    { id: "h2", label: "Heading 2" },
    { id: "h3", label: "Heading 3" },
    { id: "quote", label: "Quote" },
  ];

  function paragraphStyle(): ParagraphStyle {
    void version;
    if (!editor) return "normal";
    for (const level of [1, 2, 3] as const) if (editor.isActive("heading", { level })) return `h${level}`;
    return editor.isActive("blockquote") ? "quote" : "normal";
  }

  function setParagraphStyle(id: ParagraphStyle) {
    if (!editor) return;
    const inQuote = editor.isActive("blockquote");
    const chain = editor.chain().focus();
    if (inQuote && id !== "quote") chain.lift("blockquote");
    if (id === "h1" || id === "h2" || id === "h3") chain.setHeading({ level: Number(id[1]) as 1 | 2 | 3 });
    else chain.setParagraph();
    if (id === "quote" && !inQuote) chain.wrapIn("blockquote");
    chain.run();
  }

  const ALIGNMENTS: ReadonlyArray<{ value: Alignment; label: string; icon: string; key: string }> = [
    { value: "left", label: "Align left", icon: "alignLeft", key: "L" },
    { value: "center", label: "Center", icon: "alignCenter", key: "E" },
    { value: "right", label: "Align right", icon: "alignRight", key: "R" },
    { value: "justify", label: "Justify", icon: "alignJustify", key: "J" },
  ];

  function currentAlignment(): Alignment {
    return ALIGNMENTS.find((a) => aligned(a.value))?.value ?? "left";
  }

  function alignItems(): EditorMenuItem[] {
    return ALIGNMENTS.map((a) => ({
      label: a.label,
      icon: a.icon,
      hint: host.hint(a.key.toLowerCase(), { shift: true }),
      checked: aligned(a.value),
      radio: true,
      onselect: pick(() => editor?.chain().focus().setAlignment(a.value === "left" ? null : a.value).run()),
    }));
  }

  /** Split cell… and Table properties… while open. */
  let splitDialog = $state<{ cols: number; rows: number } | null>(null);
  let propsDialog = $state<{ settings: TableSettings; maxWidth: number } | null>(null);

  /**
   * The Table menu (card ux-97, D96; screen `cmpx-table-menu`), also opened by
   * a right click in a table: Outlook on the web's names for rows and
   * columns, merge and split, shading, borders, even columns, delete and
   * Table properties.
   */
  export function tableItems(): EditorMenuItem[] {
    const run = (f: (c: ReturnType<Editor["chain"]>) => ReturnType<Editor["chain"]>) => pick(() => editor && f(editor.chain().focus()).run());
    const ed = editor;
    const borders = (ed?.getAttributes("table")["borders"] as string | undefined) ?? "all";
    const shading = (ed?.getAttributes("tableCell")["background"] ?? ed?.getAttributes("tableHeader")["background"] ?? null) as string | null;
    return [
      { label: "Insert row above", icon: "rowAbove", onselect: run((c) => c.addRowBefore()) },
      { label: "Insert row below", icon: "rowBelow", onselect: run((c) => c.addRowAfter()) },
      { label: "Insert column left", icon: "columnLeft", onselect: run((c) => c.addColumnBefore()) },
      { label: "Insert column right", icon: "columnRight", onselect: run((c) => c.addColumnAfter()) },
      { label: "Merge cells", icon: "mergeCells", separator: true, disabled: !ed || !canMerge(ed), onselect: pick(() => ed && mergeSelectedCells(ed)) },
      {
        label: "Split cell…",
        icon: "splitCell",
        onselect: pick(() => {
          if (ed) splitDialog = splitDefaults(ed);
        }),
      },
      {
        label: "Cell shading",
        icon: "shading",
        separator: true,
        onselect: () => {},
        submenu: [
          ...SHADING_COLOURS.map((c) => ({ label: c.name, swatch: c.value, checked: shading === c.value, onselect: pick(() => ed && setCellShading(ed, c.value)) })),
          { label: "No colour", separator: true, onselect: pick(() => ed && setCellShading(ed, null)) },
        ],
      },
      {
        label: "Borders",
        icon: "borders",
        onselect: () => {},
        submenu: [
          { label: "All borders", checked: borders === "all", radio: true, onselect: pick(() => ed && setTableBorders(ed, "all")) },
          { label: "Outside borders", checked: borders === "outside", radio: true, onselect: pick(() => ed && setTableBorders(ed, "outside")) },
          { label: "No borders", checked: borders === "none", radio: true, onselect: pick(() => ed && setTableBorders(ed, "none")) },
        ],
      },
      { label: "Distribute columns evenly", onselect: pick(() => ed && distributeColumns(ed)) },
      { label: "Delete row", separator: true, onselect: run((c) => c.deleteRow()) },
      { label: "Delete column", onselect: run((c) => c.deleteColumn()) },
      { label: "Delete table", icon: "trash", danger: true, onselect: run((c) => c.deleteTable()) },
      {
        label: "Table properties…",
        icon: "tableProps",
        separator: true,
        onselect: pick(() => {
          const settings = ed ? tableSettings(ed) : null;
          if (ed && settings) propsDialog = { settings, maxWidth: contentWidth(ed.view) };
        }),
      },
    ];
  }

  function insertTable() {
    editor?.chain().focus().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run();
  }

  /** More's menu: its own items and the groups that did not fit, in the order of the bar. */
  /** More in plain text: Find, Replace, Word count and Switch to HTML. */
  function plainItems(): EditorMenuItem[] {
    return [
      { label: "Find", icon: "find", hint: host.hint("f"), onselect: pick(() => onfind(false)) },
      { label: "Replace", icon: "replace", hint: host.mac ? "⌥⌘F" : "Ctrl+Alt+F", onselect: pick(() => onfind(true)) },
      { label: "Word count", icon: "wordCount", onselect: pick(onwordcount) },
      { label: "Switch to HTML", icon: "plainText", separator: true, onselect: pick(() => onplaintext(false)) },
    ];
  }

  function moreItems(): EditorMenuItem[] {
    const font = fontSelectValue();
    const size = sizeValue(styleValue("fontSize"), defaultSize);
    const style = paragraphStyle();
    const item = (id: MoreItem): EditorMenuItem => {
      switch (id) {
        case "styles":
          return {
            label: "Styles",
            onselect: () => {},
            submenu: STYLES.map((s) => ({ label: s.label, preview: s.id, checked: s.id === style, radio: true, onselect: pick(() => setParagraphStyle(s.id)) })),
          };
        case "font":
          return {
            label: "Font",
            onselect: () => {},
            submenu: FONT_FAMILIES.map((f) => ({ label: f.label, checked: (f.value ?? "") === font, radio: true, onselect: pick(() => setStyle({ fontFamily: f.value ?? systemFontChoice() })) })),
          };
        case "size":
          return {
            label: "Font size",
            onselect: () => {},
            submenu: sizeOptions(styleValue("fontSize"), defaultSize).map((n) => ({ label: String(n), checked: n === size, radio: true, onselect: pick(() => setStyle({ fontSize: sizeStyle(n, defaultSize) })) })),
          };
        case "strike":
          return { label: "Strikethrough", icon: "strike", hint: host.hint("x", { shift: true }), onselect: pick(() => editor?.chain().focus().toggleStrike().run()) };
        case "clear":
          return { label: "Clear formatting", icon: "clearFormat", hint: host.hint("\\"), onselect: pick(() => editor && clearFormatting(editor)) };
        case "painter":
          return { label: painterOn ? "Format painter (keep on)" : "Format painter", icon: "painter", onselect: pick(onpainter) };
        case "outdent":
          return { label: "Decrease indent", icon: "outdent", hint: host.hint("["), onselect: pick(() => editor?.chain().focus().outdent().run()) };
        case "indent":
          return { label: "Increase indent", icon: "indent", hint: host.hint("]"), onselect: pick(() => editor?.chain().focus().indent().run()) };
        case "insertTable":
          return { label: "Insert a table", icon: "table", disabled: inTable(), onselect: pick(insertTable) };
        case "tableMenu":
          // A menu opens one submenu deep: Cell shading and Borders stay in the Table button's menu and Table properties.
          return { label: "Table", icon: "table", onselect: () => {}, submenu: tableItems().filter((i) => !i.submenu) };
        case "hr":
          return { label: "Horizontal line", icon: "horizontalLine", onselect: pick(() => editor?.chain().focus().setHorizontalRule().run()) };
        case "emoji":
          return { label: "Emoji", icon: "emoji", hint: host.mac ? host.hint("Space", { ctrl: true }) : undefined, onselect: pick(onemoji) };
        case "template":
          return { label: "Insert template", icon: "template", disabled: insertDisabled, onselect: pick(() => ontemplate("template")) };
        case "quickText":
          return { label: "Quick text", icon: "quickText", hint: host.hint("j"), disabled: insertDisabled, onselect: pick(() => ontemplate("quick-text")) };
        case "signature":
          return { label: "Signature", icon: "signature", disabled: insertDisabled, onselect: onsignature };
        case "find":
          return { label: "Find", icon: "find", hint: host.hint("f"), onselect: pick(() => onfind(false)) };
        case "replace":
          return { label: "Replace", icon: "replace", hint: host.mac ? "⌥⌘F" : "Ctrl+Alt+F", onselect: pick(() => onfind(true)) };
        case "wordCount":
          return { label: "Word count", icon: "wordCount", onselect: pick(onwordcount) };
        case "plainText":
          return { label: "Switch to plain text", icon: "plainText", onselect: pick(() => onplaintext(true)) };
      }
    };
    return moreSections(folded, inTable()).flatMap((section, i) => section.map((id, k) => ({ ...item(id), separator: i > 0 && k === 0 })));
  }
</script>

{#if plain}
  <!-- Plain text (card ux-97, screen `cmpx-plain-text`): no formatting, one compact row. -->
  <div
    class="toolbar plain"
    role="toolbar"
    aria-label="Formatting"
    tabindex="-1"
    style={TOOLBAR_VARS}
    use:host.roving
    onmousedown={(e) => {
      if (e.target instanceof HTMLElement && e.target.closest("button")) e.preventDefault();
    }}
  >
    <button title="Undo ({MOD}+Z)" aria-label="Undo" onclick={() => editor?.chain().focus().undo().run()} disabled={!canHistory("undo")}><Icon name="undo" /></button>
    <button title="Redo (Shift+{MOD}+Z)" aria-label="Redo" onclick={() => editor?.chain().focus().redo().run()} disabled={!canHistory("redo")}><Icon name="redo" /></button>
    <span class="tool-sep" aria-hidden="true"></span>
    <span class="plain-label"><Icon name="plainText" size={14} />Plain text</span>
    <span class="plain-fill"></span>
    <button class="to-html" title="Switch to HTML" onclick={() => onplaintext(false)}>Switch to HTML</button>
    <button
      class:on={host.openMenuLabel() === "More formatting"}
      aria-haspopup="menu"
      title="More"
      aria-label="More formatting"
      onclick={(e) => host.openMenu(e.currentTarget, "More formatting", plainItems())}><Icon name="more" /></button
    >
  </div>
{:else}
<!-- Buttons keep the editor's focus and selection. One row; groups that do not fit move into More (card ux-94, D93). -->
<div
  class="toolbar"
  role="toolbar"
  aria-label="Formatting"
  tabindex="-1"
  style={TOOLBAR_VARS}
  bind:this={toolbarElement}
  use:host.roving
  onmousedown={(e) => {
    if (e.target instanceof HTMLElement && e.target.closest("button")) e.preventDefault();
  }}
>
  <button title="Undo ({MOD}+Z)" aria-label="Undo" onclick={() => editor?.chain().focus().undo().run()} disabled={!canHistory("undo")}><Icon name="undo" /></button>
  <button title="Redo (Shift+{MOD}+Z)" aria-label="Redo" onclick={() => editor?.chain().focus().redo().run()} disabled={!canHistory("redo")}><Icon name="redo" /></button>
  {#if !folded.has("styles")}
    <span class="tool-sep" aria-hidden="true"></span>
    <select class="styles" aria-label="Styles" title="Styles" value={paragraphStyle()} onchange={(e) => setParagraphStyle(e.currentTarget.value as ParagraphStyle)}>
      {#each STYLES as s (s.id)}
        <option value={s.id}>{s.label}</option>
      {/each}
    </select>
    <select class="font" aria-label="Font" title="Font" value={fontSelectValue()} onchange={(e) => setStyle({ fontFamily: e.currentTarget.value === "" ? systemFontChoice() : e.currentTarget.value })}>
      {#each FONT_FAMILIES as font (font.label)}
        <option value={font.value ?? ""}>{font.label}</option>
      {/each}
    </select>
    <select class="size" aria-label="Font size" title="Font size" value={String(sizeValue(styleValue("fontSize"), defaultSize))} onchange={(e) => setStyle({ fontSize: sizeStyle(Number(e.currentTarget.value), defaultSize) })}>
      {#each sizeOptions(styleValue("fontSize"), defaultSize) as size (size)}
        <option value={String(size)}>{size}</option>
      {/each}
    </select>
  {/if}
  <span class="tool-sep" aria-hidden="true"></span>
  <button class:on={active("bold")} aria-pressed={active("bold")} title="Bold ({MOD}+B)" aria-label="Bold" onclick={() => editor?.chain().focus().toggleBold().run()}><b>B</b></button>
  <button class:on={active("italic")} aria-pressed={active("italic")} title="Italic ({MOD}+I)" aria-label="Italic" onclick={() => editor?.chain().focus().toggleItalic().run()}><i>I</i></button>
  <button class:on={active("underline")} aria-pressed={active("underline")} title="Underline ({MOD}+U)" aria-label="Underline" onclick={() => editor?.chain().focus().toggleUnderline().run()}><u>U</u></button>
  <ColourPicker label="Text colour" noneLabel="Automatic" initial={TEXT_COLOUR_INITIAL} colours={TEXT_COLOURS} onpick={(v) => setStyle({ color: v })} />
  <ColourPicker label="Highlight" noneLabel="No highlight" icon="highlight" initial={HIGHLIGHT_INITIAL} colours={HIGHLIGHT_COLOURS} onpick={(v) => setStyle({ backgroundColor: v })} />
  <span class="tool-sep" aria-hidden="true"></span>
  <button class:on={active("bulletList")} aria-pressed={active("bulletList")} title="Bulleted list" aria-label="Bulleted list" onclick={() => editor?.chain().focus().toggleBulletList().run()}><Icon name="bulletList" /></button>
  <button class:on={active("orderedList")} aria-pressed={active("orderedList")} title="Numbered list" aria-label="Numbered list" onclick={() => editor?.chain().focus().toggleOrderedList().run()}><Icon name="numberedList" /></button>
  <button class="wide" aria-haspopup="menu" title="Align" aria-label="Align" onclick={(e) => host.openMenu(e.currentTarget, "Align", alignItems())}
    ><Icon name={ALIGNMENTS.find((a) => a.value === currentAlignment())?.icon ?? "alignLeft"} /><Icon name="chevronDown" size={10} /></button
  >
  <span class="tool-sep" aria-hidden="true"></span>
  <button class:on={active("link")} aria-pressed={active("link")} title="Insert link ({MOD}+K)" aria-label="Insert link" onclick={onlink}><Icon name="link" /></button>
  {@render picture()}
  {#if !folded.has("table")}
    <button title="Insert a table" aria-label="Insert a table" onclick={insertTable} disabled={inTable()}><Icon name="table" /></button>
    {#if inTable()}
      <button class="wide" aria-haspopup="menu" title="Table" aria-label="Table" onclick={(e) => host.openMenu(e.currentTarget, "Table", tableItems())}
        ><Icon name="table" /><Icon name="chevronDown" size={10} /></button
      >
    {/if}
  {/if}
  {#if !folded.has("insert")}
    <span class="tool-sep" aria-hidden="true"></span>
    {@render insert()}
  {/if}
  <span class="tool-fill" aria-hidden="true"></span>
  <span class="menu-wrap end">
    <button class:on={host.openMenuLabel() === "More formatting"} aria-haspopup="menu" title="More formatting" aria-label="More formatting" onclick={(e) => host.openMenu(e.currentTarget, "More formatting", moreItems())}><Icon name="more" /></button>
    {@render insertMenus(folded.has("insert"))}
  </span>
</div>
{/if}

{#if splitDialog}
  <SplitCellDialog
    cols={splitDialog.cols}
    rows={splitDialog.rows}
    onsave={(c, r) => {
      splitDialog = null;
      if (editor) splitCurrentCell(editor, c, r);
    }}
    oncancel={() => {
      splitDialog = null;
      editor?.commands.focus();
    }}
  />
{/if}
{#if propsDialog}
  <TablePropertiesDialog
    settings={propsDialog.settings}
    maxWidth={propsDialog.maxWidth}
    onsave={(s) => {
      propsDialog = null;
      if (editor) applyTableSettings(editor, s);
    }}
    oncancel={() => {
      propsDialog = null;
      editor?.commands.focus();
    }}
  />
{/if}

<style>
  /* One row that never wraps or scrolls (card ux-94, D93): every part has a
     fixed width from `toolbarFit.ts` (the --tb-* properties), and groups that
     do not fit move into More. The buttons the app passes in as snippets get
     these rules through :global, but only the toolbar's own buttons: the
     buttons inside the menus those snippets open are not styled here.
     `.toolbar.toolbar` keeps the specificity the rules had in the composer,
     above the application's own button rules. */
  .toolbar {
    display: flex;
    align-items: center;
    gap: var(--tb-gap);
    padding: var(--space-2) var(--tb-pad);
    border-bottom: 1px solid var(--line);
    background: var(--surface-sunken);
    flex-wrap: nowrap;
    min-width: 0;
    /* Its row of fixed widths must not widen the composer; what does not fit goes into More. */
    contain: inline-size;
  }
  .toolbar.toolbar > :global(button),
  .toolbar.toolbar :global(.menu-wrap > button),
  .toolbar.toolbar :global(.colour-wrap > button) {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--tb-btn);
    min-height: 28px;
    min-width: 0;
    padding: 0;
    border-color: transparent;
    background: transparent;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .toolbar.toolbar > :global(button:hover:not(:disabled)),
  .toolbar.toolbar :global(.menu-wrap > button:hover:not(:disabled)),
  .toolbar.toolbar :global(.colour-wrap > button:hover:not(:disabled)) {
    background: var(--surface-hover);
    color: var(--text);
  }
  .toolbar.toolbar > :global(button.on),
  .toolbar.toolbar :global(.menu-wrap > button.on) {
    background: var(--surface-selected);
    color: var(--text);
  }
  .toolbar.toolbar > :global(button:active:not(:disabled)),
  .toolbar.toolbar :global(.menu-wrap > button:active:not(:disabled)),
  .toolbar.toolbar :global(.colour-wrap > button:active:not(:disabled)) {
    background: var(--surface-pressed);
  }
  .toolbar.toolbar > :global(button.wide),
  .toolbar.toolbar :global(.menu-wrap > button.wide) {
    width: var(--tb-wide);
    gap: 1px;
  }
  /* Plain text (screen `cmpx-plain-text`). */
  .plain-label {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 10px;
    border-radius: 999px;
    background: var(--surface-hover);
    color: var(--text-secondary);
    font-size: var(--text-sm);
    font-weight: 500;
  }
  .plain-fill {
    flex: 1;
  }
  .toolbar.toolbar > button.to-html {
    width: auto;
    padding: 0 8px;
    color: var(--accent);
    font-weight: 600;
    font-size: var(--text-sm);
  }
  /* Text colour and Highlight: the letter or highlighter over a bar (card ux-125); the bar's colour is the user's, not a theme token. */
  .toolbar.toolbar :global(.colour-wrap > button) {
    flex-direction: column;
    gap: 1px;
  }
  .toolbar.toolbar :global(.colour-wrap > button[aria-expanded="true"]) {
    background: var(--surface-selected);
    color: var(--text);
  }
  .tool-sep {
    flex: none;
    width: 1px;
    height: 16px;
    margin: 0 calc((var(--tb-sep) - 1px) / 2);
    background: var(--line-strong);
  }
  .tool-fill {
    flex: 1 1 0;
    min-width: 0;
  }
  .toolbar :global(.menu-wrap) {
    position: relative;
    display: inline-flex;
  }
  .menu-wrap.end :global(.template-menu) {
    left: auto;
    right: 0;
  }
  .toolbar select {
    flex: none;
    min-height: 28px;
    min-width: 0;
    font: inherit;
    font-size: var(--text-sm);
    /* Narrow boxes with a 10 px chevron, as the approved screen draws them, so
       "System font" and "11" fit (card ux-126). */
    padding-left: 8px;
    padding-right: 19px;
    background-position: right 5px center;
    background-size: 10px 10px;
  }
  .toolbar .styles {
    width: var(--tb-styles);
  }
  .toolbar .font {
    width: var(--tb-font);
  }
  .toolbar .size {
    width: var(--tb-size);
  }
</style>
