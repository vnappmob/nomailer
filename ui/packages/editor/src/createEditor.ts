/**
 * The editor factory: one place that knows which extensions each of NoMailer's
 * editors uses, so no other code needs to import TipTap (D94).
 */

import { Editor, type EditorOptions, type JSONContent } from "@tiptap/core";
import { ComposerKeys } from "./composerKeys.ts";
import { editorExtensions } from "./extensions.ts";
import { ResizablePicture } from "./pictureView.ts";
import { TableResize } from "./tables.ts";
import { FindReplace } from "./findReplace.ts";
import { PlainMode } from "./plainMode.ts";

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
  /** Composer only: load the remote pictures of the original (card ux-134, D115); without it they are boxes. */
  remotePictures?: boolean;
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
      ? [...base.filter((e) => e.name !== "image"), ResizablePicture.configure({ remotePictures: options.remotePictures === true }), ComposerKeys.configure({ onLink: options.onLink ?? (() => {}) }), TableResize, FindReplace, PlainMode]
      : base;
  // TipTap merges its defaults only for keys that are absent: an undefined
  // `editorProps` replaces them and breaks the editor, so unset options are left out.
  const config: Partial<EditorOptions> = { injectCSS: false, extensions };
  if (options.element) config.element = options.element;
  if (options.content !== undefined) config.content = options.content;
  if (options.editorProps) config.editorProps = options.editorProps;
  if (options.onUpdate) config.onUpdate = options.onUpdate;
  if (options.onTransaction) config.onTransaction = options.onTransaction;
  return new Editor(config);
}

/** The HTML of a document, as the editors write it; for changing a body without touching the one on screen. */
export function contentToHtml(content: JSONContent): string {
  const scratch = new Editor({ injectCSS: false, extensions: editorExtensions(), content });
  const html = scratch.getHTML();
  scratch.destroy();
  return html;
}
