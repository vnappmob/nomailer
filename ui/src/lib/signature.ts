import { Editor, Extension, Mark, Node, mergeAttributes, type JSONContent } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { Blockquote } from "@tiptap/extension-blockquote";
import { Table, TableCell, TableHeader, TableRow } from "@tiptap/extension-table";
import { clampIndent, INDENT_STEP_PX, type Alignment } from "./composerFormat";

/** Where the composer inserts a signature: new messages only, or also replies and forwards. */
export type SignaturePlacement = "new" | "all";

const PLACEMENT_KEY = "signaturePlacement";

export const DATA_PICTURE = /^data:image\/(png|jpeg|gif|webp);base64,/i;

/**
 * A picture held as a `data:` URL (card p2-sig-01). Any other source is not
 * parsed, so a remote or relative picture never enters the editor and is
 * never fetched (invariant 7); the core's allow-list says the same.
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
      src: { default: null },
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

/** The editor's extensions, shared by the composer and the signature dialog. */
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
    // Borders and padding as attributes, so other mail clients draw the grid
    // (the core keeps `border`, `cellpadding` and `border-collapse`).
    Table.configure({
      resizable: false,
      HTMLAttributes: { border: "1", cellpadding: "6", style: "border-collapse: collapse" },
    }),
    TableRow,
    TableHeader,
    TableCell,
  ];
}

/** Reads the preference; a per-installation convenience, so a failure gives the default. */
export function loadPlacement(): SignaturePlacement {
  try {
    return localStorage.getItem(PLACEMENT_KEY) === "new" ? "new" : "all";
  } catch {
    return "all";
  }
}

export function savePlacement(placement: SignaturePlacement) {
  try {
    localStorage.setItem(PLACEMENT_KEY, placement);
  } catch {
    // The choice then lasts until the app closes.
  }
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
