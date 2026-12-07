/**
 * The editor factory: one place that knows which extensions each of NoMailer's
 * editors uses, so no other code needs to import TipTap (D94).
 */

import { Editor, type EditorOptions, type JSONContent } from "@tiptap/core";
import { ComposerKeys } from "./composerKeys.ts";
import { editorExtensions } from "./extensions.ts";
import { ResizablePicture } from "./pictureView.ts";

export type EditorKind = "composer" | "signature" | "template";

export interface CreateEditorOptions {
  /**
   * Which editor this is. The composer has resize handles on pictures and the
   * keys of D93; the signature and template editors keep the plain set.
   */
  kind: EditorKind;
  /** Where the editor mounts; omit for an editor that is never shown. */
  element?: HTMLElement;
  /** HTML or a document. */
  content?: string | JSONContent;
  /** Composer only: the editor asks the app to open its link dialog (Mod+K). */
  onLink?: () => void;
  /** Handlers for paste, drop, text input and attributes; the app owns what they do. */
  editorProps?: EditorOptions["editorProps"];
  onUpdate?: EditorOptions["onUpdate"];
  onTransaction?: EditorOptions["onTransaction"];
}

/** Makes an editor. The application's CSP allows no inline style element, so the editor's own CSS is never injected. */
export function createEditor(options: CreateEditorOptions): Editor {
  const base = editorExtensions();
  const extensions =
    options.kind === "composer"
      ? [...base.filter((e) => e.name !== "image"), ResizablePicture, ComposerKeys.configure({ onLink: options.onLink ?? (() => {}) })]
      : base;
  return new Editor({
    element: options.element,
    injectCSS: false,
    extensions,
    content: options.content,
    editorProps: options.editorProps,
    onUpdate: options.onUpdate,
    onTransaction: options.onTransaction,
  });
}

/** The HTML of a document, as the editors write it; for changing a body without touching the one on screen. */
export function contentToHtml(content: JSONContent): string {
  const scratch = new Editor({ injectCSS: false, extensions: editorExtensions(), content });
  const html = scratch.getHTML();
  scratch.destroy();
  return html;
}
