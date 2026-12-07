/**
 * The composer's own editing commands and keys (card ux-94, D93; "Composer
 * toolbar and editing at Outlook level" in docs/02-architecture.md):
 * Strikethrough on Shift+Mod+X, Clear formatting on Mod+\, the link dialog on
 * Mod+K, and the Format painter. None of the keys is bound in `shortcuts.ts`
 * or in the macOS menu.
 */

import { Extension, type Editor } from "@tiptap/core";
import type { Mark } from "@tiptap/pm/model";

/** Marks that carry text formatting: what Clear formatting removes and the Format painter copies. Links are not formatting. */
const FORMAT_MARKS = ["bold", "italic", "underline", "strike", "textStyle", "code"];

/**
 * Clear formatting: removes the text formatting of the selection (links
 * stay), turns headings and quotes back into paragraphs and removes alignment
 * and indent. Lists stay.
 */
export function clearFormatting(editor: Editor): boolean {
  const inQuote = editor.isActive("blockquote");
  const chain = editor
    .chain()
    .focus()
    .command(({ tr, state }) => {
      const { from, to, empty } = state.selection;
      for (const name of FORMAT_MARKS) {
        const type = state.schema.marks[name];
        if (type) tr.removeMark(from, to, type);
      }
      if (empty) tr.setStoredMarks((tr.storedMarks ?? state.selection.$from.marks()).filter((m) => !FORMAT_MARKS.includes(m.type.name)));
      return true;
    });
  if (editor.isActive("heading")) chain.setParagraph();
  if (inQuote) chain.lift("blockquote");
  return chain
    .command(({ tr }) => {
      const { from, to } = tr.selection;
      tr.doc.nodesBetween(from, to, (node, pos) => {
        if (node.type.name !== "paragraph" && node.type.name !== "heading") return true;
        if (node.attrs["textAlign"] != null || (Number(node.attrs["indent"]) || 0) > 0) {
          tr.setNodeMarkup(pos, undefined, { ...node.attrs, textAlign: null, indent: 0 });
        }
        return false;
      });
      return true;
    })
    .run();
}

/** The formatting the Format painter copied: the format marks at the cursor. */
export type CopiedFormat = ReadonlyArray<{ type: string; attrs: Record<string, unknown> }>;

/** Copies the text formatting at the start of the selection. */
export function copyFormat(editor: Editor): CopiedFormat {
  const { state } = editor;
  const marks: readonly Mark[] = state.storedMarks ?? state.selection.$from.marks();
  return marks.filter((m) => FORMAT_MARKS.includes(m.type.name)).map((m) => ({ type: m.type.name, attrs: { ...m.attrs } }));
}

/** Gives the selection exactly the copied formatting; false when nothing is selected. */
export function pasteFormat(editor: Editor, format: CopiedFormat): boolean {
  if (editor.state.selection.empty) return false;
  return editor
    .chain()
    .command(({ tr, state }) => {
      const { from, to } = state.selection;
      for (const name of FORMAT_MARKS) {
        const type = state.schema.marks[name];
        if (type) tr.removeMark(from, to, type);
      }
      for (const m of format) {
        const type = state.schema.marks[m.type];
        if (type) tr.addMark(from, to, type.create(m.attrs));
      }
      return true;
    })
    .run();
}

export interface ComposerKeysOptions {
  /** Opens the link dialog (Mod+K). */
  onLink: () => void;
}

/** Keys of the composer's editor. */
export const ComposerKeys = Extension.create<ComposerKeysOptions>({
  name: "composerKeys",
  addOptions() {
    return { onLink: () => {} };
  },
  addKeyboardShortcuts() {
    return {
      "Mod-Shift-x": () => this.editor.commands.toggleStrike(),
      "Mod-\\": () => clearFormatting(this.editor),
      "Mod-k": () => {
        this.options.onLink();
        return true;
      },
    };
  },
});
