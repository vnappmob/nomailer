/**
 * @nomailer/editor: NoMailer's message editor (D94). The package imports
 * nothing from the application; what the editor needs from the app comes in as
 * options, callbacks and snippets, and what it gives back is HTML and events.
 */

export { createEditor, contentToHtml, type CreateEditorOptions, type EditorKind } from "./src/createEditor.ts";
export { applyTextStyle, DATA_PICTURE, editorExtensions, findRun, isBlank, signatureNodes, type TextStyleAttrs } from "./src/extensions.ts";
export { applyPasteChoice, selectedPicture, setPictureAttrs, type PasteChoice, type PasteRange } from "./src/editorCommands.ts";
export { clearFormatting, copyFormat, pasteFormat, type CopiedFormat } from "./src/composerKeys.ts";
export { naturalSize } from "./src/pictureView.ts";
export { cleanPastedHtml, textParagraphs } from "./src/pasteClean.ts";
export { EDIT_ORIGINAL, FRAME_NOTE, freshNodes, startsWithOriginal } from "./src/quoteBlock.ts";
export * from "./src/composerFormat.ts";
export { linkAddress } from "./src/linkDialog.ts";
export * from "./src/tableGrid.ts";
export * from "./src/findText.ts";
export { countedParagraphs, endFind, findState, findStep, originalStart, replaceAll, replaceCurrent, setFind } from "./src/findReplace.ts";
export { applyTableSettings, setCellShading, setTableBorders, splitCurrentCell, tableSettings, type TableSettings } from "./src/tables.ts";
export { default as Toolbar } from "./src/Toolbar.svelte";
export { default as LinkDialog } from "./src/LinkDialog.svelte";
export { default as AltTextDialog } from "./src/AltTextDialog.svelte";
export { default as FindBar } from "./src/FindBar.svelte";
export { default as WordCountDialog } from "./src/WordCountDialog.svelte";
export { lossLines, pictureFile, plainLosses, toPlainText, type PlainLosses, type PlainPicture } from "./src/plainText.ts";
export { isPlain, setPlainMode, switchToPlainText } from "./src/plainMode.ts";
export { default as PlainTextDialog } from "./src/PlainTextDialog.svelte";
export { default as SplitCellDialog } from "./src/SplitCellDialog.svelte";
export { default as TablePropertiesDialog } from "./src/TablePropertiesDialog.svelte";
export type { ColourPickerComponent, EditorMenuItem, IconComponent, ToolbarHost } from "./src/types.ts";

export type { Editor, JSONContent } from "@tiptap/core";
export type { Transaction } from "@tiptap/pm/state";
