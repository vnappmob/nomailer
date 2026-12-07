/**
 * The editor side of plain text (card ux-97, D96): switching the body once,
 * and keeping it lines afterwards. While plain text is on, anything that
 * would add formatting (a paste, a shortcut) is turned back into lines in
 * the same step, and pictures that arrive are handed to the app.
 */
import { Extension, type Editor, type JSONContent } from "@tiptap/core";
import { EditorState, Plugin, PluginKey, TextSelection } from "@tiptap/pm/state";
import { cleanPlainContent, linesToContent, needsPlainCleanup, toPlainText, type PlainNode, type PlainPicture } from "./plainText.ts";

interface PlainStorage {
  on: boolean;
  /** Pictures taken out of the body by a cleanup, for the app to attach. */
  onpictures: ((pictures: PlainPicture[]) => void) | null;
}

const plainKey = new PluginKey("nmPlain");

export const PlainMode = Extension.create<object, PlainStorage>({
  name: "nmPlain",
  addStorage() {
    return { on: false, onpictures: null };
  },
  addProseMirrorPlugins() {
    const storage = this.storage;
    return [
      new Plugin({
        key: plainKey,
        appendTransaction(transactions, _old, state) {
          if (!storage.on || !transactions.some((t) => t.docChanged || t.storedMarksSet)) return null;
          const content = (state.doc.toJSON() as JSONContent).content as PlainNode[];
          if (!needsPlainCleanup(content)) {
            return state.storedMarks && state.storedMarks.length > 0 ? state.tr.setStoredMarks([]) : null;
          }
          const { lines, pictures } = cleanPlainContent(content);
          const doc = state.schema.nodeFromJSON({ type: "doc", content: linesToContent(lines) });
          const tr = state.tr.replaceWith(0, state.doc.content.size, doc.content);
          const at = Math.min(state.selection.to, tr.doc.content.size);
          tr.setSelection(TextSelection.near(tr.doc.resolve(at), -1)).setStoredMarks([]);
          if (pictures.length > 0 && storage.onpictures) {
            const hand = storage.onpictures;
            queueMicrotask(() => hand(pictures));
          }
          return tr;
        },
      }),
    ];
  },
});

function storageOf(editor: Editor): PlainStorage | null {
  return ((editor.storage as unknown as Record<string, PlainStorage | undefined>).nmPlain ?? null) as PlainStorage | null;
}

/** True while the body is plain text. */
export function isPlain(editor: Editor | null): boolean {
  return editor ? (storageOf(editor)?.on ?? false) : false;
}

/** Turns plain text on or off without changing the body (a draft opened in plain text, Switch to HTML). */
export function setPlainMode(editor: Editor, on: boolean, onpictures: ((pictures: PlainPicture[]) => void) | null = null): void {
  const s = storageOf(editor);
  if (!s) return;
  s.on = on;
  s.onpictures = onpictures;
}

/**
 * Switches the body to plain text: converts it and starts a new Undo
 * history, so Undo cannot bring the formatting back (screen
 * `cmpx-plain-text-confirm`). `signature` is the signature's position range.
 * Returns the pictures taken out of the body.
 */
export function switchToPlainText(
  editor: Editor,
  signature: { from: number; to: number } | null,
  onpictures: ((pictures: PlainPicture[]) => void) | null = null,
): PlainPicture[] {
  const state = editor.state;
  // The signature as top-level block indexes.
  let range: { from: number; to: number } | null = null;
  if (signature) {
    let from = -1;
    let to = -1;
    state.doc.forEach((node, offset, index) => {
      if (offset >= signature.from && offset + node.nodeSize <= signature.to) {
        if (from < 0) from = index;
        to = index + 1;
      }
    });
    if (from >= 0) range = { from, to };
  }
  const content = (state.doc.toJSON() as JSONContent).content as PlainNode[];
  const { lines, pictures } = toPlainText(content, range);
  const doc = state.schema.nodeFromJSON({ type: "doc", content: linesToContent(lines) });
  setPlainMode(editor, true, onpictures);
  const fresh = EditorState.create({ doc, plugins: state.plugins, selection: TextSelection.atStart(doc) });
  editor.view.updateState(fresh);
  return pictures;
}
