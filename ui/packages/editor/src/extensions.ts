import { Editor, Extension, Mark, Node, mergeAttributes, type JSONContent } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { Blockquote } from "@tiptap/extension-blockquote";
import { NmTable, NmTableCell, NmTableHeader, NmTableRow } from "./tables.ts";
import { Plugin, PluginKey, type Transaction } from "@tiptap/pm/state";
import { Fragment, Slice, type Node as DocNode } from "@tiptap/pm/model";
import { KnownPictures, ORIGINAL_SRC, originalAddress } from "./originalPictures.ts";
import { clampIndent, INDENT_STEP_PX, type Alignment } from "./composerFormat.ts";

export const DATA_PICTURE = /^data:image\/(png|jpeg|gif|webp);base64,/i;

const pictureKey = new PluginKey<KnownPictures>("nmPicture");

/** Notes the addresses of every original picture in the document. */
function note(known: KnownPictures, doc: DocNode) {
  doc.descendants((node) => {
    if (node.type.name === "image") known.add(node.attrs["original"]);
  });
}

const isStranger = (known: KnownPictures, node: DocNode) =>
  node.type.name === "image" && node.attrs["original"] !== null && !known.has(node.attrs["original"] as string);

/**
 * Pasted content without the original pictures this editor never held, so a
 * page cannot put a remote picture into a message (D115). It looks at the
 * nodes the editor inserts, not at the HTML: HTML written out and parsed
 * again can give another tree than the one that was checked.
 */
function withoutStrangers(known: KnownPictures, content: Fragment): Fragment {
  const kept: DocNode[] = [];
  let changed = false;
  content.forEach((node) => {
    if (isStranger(known, node)) {
      changed = true;
      return;
    }
    const inner = withoutStrangers(known, node.content);
    changed ||= inner !== node.content;
    kept.push(inner === node.content ? node : node.copy(inner));
  });
  return changed ? Fragment.fromArray(kept) : content;
}

/** The same for content inserted by a command: removes such pictures from `from` to `to` before the editor draws them. */
export function dropStrangers(editor: Editor, tr: Transaction, from: number, to: number): void {
  const known = pictureKey.getState(editor.state);
  if (!known) return;
  note(known, editor.state.doc);
  const found: number[] = [];
  tr.doc.nodesBetween(from, Math.min(to, tr.doc.content.size), (node, pos) => {
    if (isStranger(known, node)) found.push(pos);
  });
  for (const pos of found.reverse()) tr.delete(pos, pos + 1);
}

/**
 * A picture held as a `data:` URL (card p2-sig-01), or a remote picture of
 * the original of a reply or forward, held without a source (`original`, card
 * ux-134). Any other source is not parsed, so a remote or relative picture
 * from elsewhere never enters the editor, and what is written out never
 * fetches (invariant 7); the core's allow-list says the same.
 */
export const Picture = Node.create({
  name: "image",
  inline: true,
  group: "inline",
  atom: true,
  draggable: true,
  selectable: true,
  addAttributes() {
    const number = (name: string) => ({
      default: null,
      parseHTML: (el: HTMLElement) => {
        const n = Number(el.getAttribute(name));
        return Number.isInteger(n) && n >= 1 && n <= 2000 ? n : null;
      },
    });
    return {
      src: {
        default: null,
        parseHTML: (el: HTMLElement) => {
          const src = el.getAttribute("src") ?? "";
          return DATA_PICTURE.test(src) ? src : null;
        },
      },
      original: {
        default: null,
        // A picture the message carries wins, as in the core.
        parseHTML: (el: HTMLElement) =>
          DATA_PICTURE.test(el.getAttribute("src") ?? "") ? null : originalAddress(el.getAttribute(ORIGINAL_SRC)),
        renderHTML: (a: Record<string, unknown>) => (a["original"] ? { [ORIGINAL_SRC]: a["original"] } : {}),
      },
      alt: { default: null },
      width: number("width"),
      height: number("height"),
    };
  },
  parseHTML() {
    return [
      {
        tag: "img[src]",
        getAttrs: (el) => (DATA_PICTURE.test((el as HTMLElement).getAttribute("src") ?? "") ? null : false),
      },
      {
        tag: `img[${ORIGINAL_SRC}]`,
        getAttrs: (el) => (originalAddress((el as HTMLElement).getAttribute(ORIGINAL_SRC)) ? null : false),
      },
    ];
  },
  addProseMirrorPlugins() {
    const editor = this.editor;
    const known = new KnownPictures();
    // What is copied, cut or dragged may be pasted after it left the document.
    const remember = () => {
      note(known, editor.state.doc);
      return false;
    };
    return [
      new Plugin<KnownPictures>({
        key: pictureKey,
        state: { init: () => known, apply: (_tr, value) => value },
        props: {
          handleDOMEvents: { copy: remember, cut: remember, dragstart: remember },
          transformPasted: (slice) => {
            note(known, editor.state.doc);
            const content = withoutStrangers(known, slice.content);
            return content === slice.content ? slice : new Slice(content, slice.openStart, slice.openEnd);
          },
        },
      }),
    ];
  },
  renderHTML({ HTMLAttributes }) {
    return ["img", mergeAttributes(HTMLAttributes)];
  },
});

/** Styles a span may carry; the core's allow-list keeps exactly these (card p4-18 added font and highlight). */
export interface TextStyleAttrs {
  color: string | null;
  fontSize: string | null;
  fontFamily: string | null;
  backgroundColor: string | null;
}

const STYLE_KEYS: ReadonlyArray<[keyof TextStyleAttrs, string]> = [
  ["color", "color"],
  ["fontSize", "font-size"],
  ["fontFamily", "font-family"],
  ["backgroundColor", "background-color"],
];

/** Text colour, size, font and highlight on a span. */
export const TextStyle = Mark.create({
  name: "textStyle",
  addAttributes() {
    const attrs: Record<string, unknown> = {};
    for (const [key, css] of STYLE_KEYS) {
      attrs[key] = {
        default: null,
        parseHTML: (el: HTMLElement) => el.style.getPropertyValue(css) || null,
        renderHTML: (a: Record<string, unknown>) => (a[key] ? { style: `${css}: ${String(a[key])}` } : {}),
      };
    }
    return attrs;
  },
  parseHTML() {
    return [
      {
        tag: "span[style]",
        getAttrs: (el) => {
          const style = (el as HTMLElement).style;
          return STYLE_KEYS.some(([, css]) => style.getPropertyValue(css)) ? null : false;
        },
      },
    ];
  },
  renderHTML({ HTMLAttributes }) {
    return ["span", mergeAttributes(HTMLAttributes), 0];
  },
});

/** Sets or clears styles of the selection; a span left with no style goes. */
export function applyTextStyle(editor: Editor, change: Partial<TextStyleAttrs>) {
  const current = editor.getAttributes("textStyle") as Partial<TextStyleAttrs>;
  const next: TextStyleAttrs = {
    color: current.color ?? null,
    fontSize: current.fontSize ?? null,
    fontFamily: current.fontFamily ?? null,
    backgroundColor: current.backgroundColor ?? null,
    ...change,
  };
  const chain = editor.chain().focus();
  if (Object.values(next).every((v) => v === null)) chain.unsetMark("textStyle").run();
  else chain.setMark("textStyle", next).run();
}

declare module "@tiptap/core" {
  interface Commands<ReturnType> {
    blockFormat: {
      /** Aligns the paragraphs and headings of the selection; `null` removes the alignment. */
      setAlignment: (align: Alignment | null) => ReturnType;
      /** Indents the selection one step, or nests the list item. */
      indent: () => ReturnType;
      /** Removes one step of indent, or lifts the list item. */
      outdent: () => ReturnType;
    };
  }
}

const BLOCKS = ["paragraph", "heading"];

/**
 * Alignment and indent on paragraphs and headings (card p4-18), written as
 * `text-align` and `margin-left` styles, which the core keeps on `p` and
 * `h1`–`h3`. In a list, indent nests the item instead, as in Outlook.
 */
export const BlockFormat = Extension.create({
  name: "blockFormat",
  addGlobalAttributes() {
    return [
      {
        types: BLOCKS,
        attributes: {
          textAlign: {
            default: null,
            parseHTML: (el: HTMLElement) => {
              const a = el.style.textAlign;
              return a === "left" || a === "center" || a === "right" || a === "justify" ? a : null;
            },
            renderHTML: (a: Record<string, unknown>) => (a["textAlign"] ? { style: `text-align: ${String(a["textAlign"])}` } : {}),
          },
          indent: {
            default: 0,
            parseHTML: (el: HTMLElement) => clampIndent(Math.round(parseInt(el.style.marginLeft || "0", 10) / INDENT_STEP_PX)),
            renderHTML: (a: Record<string, unknown>) => {
              const n = Number(a["indent"]) || 0;
              return n > 0 ? { style: `margin-left: ${n * INDENT_STEP_PX}px` } : {};
            },
          },
        },
      },
    ];
  },
  addCommands() {
    const changeIndent =
      (step: number) =>
      () =>
      ({ editor, state, tr, dispatch }: { editor: Editor; state: Editor["state"]; tr: Editor["state"]["tr"]; dispatch?: unknown }) => {
        if (editor.isActive("listItem")) {
          return step > 0 ? editor.commands.sinkListItem("listItem") : editor.commands.liftListItem("listItem");
        }
        let changed = false;
        state.doc.nodesBetween(state.selection.from, state.selection.to, (node, pos) => {
          if (!BLOCKS.includes(node.type.name)) return true;
          const indent = clampIndent((Number(node.attrs["indent"]) || 0) + step);
          if (indent !== node.attrs["indent"]) {
            tr.setNodeMarkup(pos, undefined, { ...node.attrs, indent });
            changed = true;
          }
          return false;
        });
        if (changed && dispatch) (dispatch as (t: typeof tr) => void)(tr);
        return changed;
      };
    return {
      setAlignment:
        (align) =>
        ({ commands }) =>
          BLOCKS.map((type) => commands.updateAttributes(type, { textAlign: align })).some(Boolean),
      indent: changeIndent(1),
      outdent: changeIndent(-1),
    };
  },
  addKeyboardShortcuts() {
    return {
      "Mod-]": () => this.editor.commands.indent(),
      "Mod-[": () => this.editor.commands.outdent(),
      "Mod-Shift-l": () => this.editor.commands.setAlignment("left"),
      "Mod-Shift-e": () => this.editor.commands.setAlignment("center"),
      "Mod-Shift-r": () => this.editor.commands.setAlignment("right"),
      "Mod-Shift-j": () => this.editor.commands.setAlignment("justify"),
    };
  },
});

/**
 * The quote block without its key binding: Mod+Shift+B is "Select recipients"
 * in the composer (card ux-25) and must not also make a quote (card ux-92).
 * Typing `> ` at the start of a line still starts one.
 */
const QuoteBlock = Blockquote.extend({
  addKeyboardShortcuts() {
    return {};
  },
});

/** The extensions of the composer, the signature editor and the template editor. */
export function editorExtensions() {
  return [
    StarterKit.configure({
      blockquote: false,
      heading: { levels: [1, 2, 3] },
      link: { openOnClick: false, autolink: true, defaultProtocol: "https" },
    }),
    QuoteBlock,
    Picture,
    TextStyle,
    BlockFormat,
    // Borders, padding, widths and shading as attributes and inline styles the
    // core keeps, so other mail clients draw them (cards p4-18 and ux-97).
    NmTable.configure({ resizable: false, View: null }),
    NmTableRow,
    NmTableHeader,
    NmTableCell,
  ];
}

/** The top-level nodes the editor makes of a signature's HTML. */
export function signatureNodes(html: string): JSONContent[] {
  if (html.trim() === "") return [];
  const scratch = new Editor({ injectCSS: false, extensions: editorExtensions(), content: html });
  const nodes = scratch.getJSON().content ?? [];
  scratch.destroy();
  return nodes;
}

/** Index of the first place where `run` appears in `nodes` as consecutive equal nodes, or -1. */
export function findRun(nodes: JSONContent[], run: JSONContent[]): number {
  if (run.length === 0) return -1;
  const wanted = run.map((n) => JSON.stringify(n));
  const have = nodes.map((n) => JSON.stringify(n));
  for (let i = 0; i + wanted.length <= have.length; i++) {
    if (wanted.every((w, k) => w === have[i + k])) return i;
  }
  return -1;
}

/** True when the nodes hold no text, link or other content, only empty paragraphs. */
export function isBlank(nodes: JSONContent[]): boolean {
  return nodes.every((n) => n.type === "paragraph" && (n.content?.length ?? 0) === 0);
}
