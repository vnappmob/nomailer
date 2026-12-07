/**
 * Editor operations the composer needs that touch ProseMirror directly: the
 * selected picture and the paste options. They live here so that only this
 * package imports TipTap (D94).
 */

import type { Editor } from "@tiptap/core";
import { closeHistory } from "@tiptap/pm/history";
import { NodeSelection, TextSelection } from "@tiptap/pm/state";
import { textParagraphs, cleanPastedHtml } from "./pasteClean.ts";

/** The picture the selection is on, with its element in the editor; null when another node or text is selected. */
export function selectedPicture(editor: Editor | null): { pos: number; img: HTMLImageElement; alt: string | null } | null {
  const sel = editor?.state.selection;
  if (!editor || !(sel instanceof NodeSelection) || sel.node.type.name !== "image") return null;
  const img = (editor.view.nodeDOM(sel.from) as HTMLElement | null)?.querySelector("img");
  if (!img) return null;
  const alt = sel.node.attrs["alt"];
  return { pos: sel.from, img, alt: typeof alt === "string" ? alt : null };
}

/** Changes the attributes of the picture at `pos` and keeps it selected; one editor step. */
export function setPictureAttrs(editor: Editor | null, pos: number, change: Record<string, unknown>) {
  editor
    ?.chain()
    .focus()
    .command(({ tr }) => {
      const node = tr.doc.nodeAt(pos);
      if (!node) return false;
      tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...change });
      tr.setSelection(NodeSelection.create(tr.doc, pos));
      return true;
    })
    .run();
}

/** How pasted content is kept: as copied, in the formatting of the place it lands, or as text only. */
export type PasteChoice = "source" | "match" | "text";

/** The last paste of formatted content: where it sits in the document and what the clipboard held. */
export interface PasteRange {
  from: number;
  to: number;
  html: string;
  text: string;
}

/**
 * Replaces the pasted content with the same clipboard kept the way `choice`
 * says, as an Undo step of its own, and returns where the content now ends.
 */
export function applyPasteChoice(editor: Editor, info: PasteRange, choice: PasteChoice): number {
  const before = editor.state.doc.content.size;
  const content = choice === "text" ? textParagraphs(info.text) : cleanPastedHtml(info.html);
  let end = info.to;
  editor
    .chain()
    .focus()
    // Each choice is an Undo step of its own, even right after the paste.
    .command(({ tr }) => {
      closeHistory(tr);
      return true;
    })
    .insertContentAt({ from: info.from, to: info.to }, content)
    .command(({ tr, state }) => {
      end = info.to + tr.doc.content.size - before;
      const textStyle = state.schema.marks["textStyle"];
      if (choice === "match" && textStyle) tr.removeMark(info.from, end, textStyle);
      tr.setSelection(TextSelection.create(tr.doc, end));
      tr.setMeta("pasteOption", true);
      return true;
    })
    .run();
  return end;
}
