/**
 * Find and Replace in the message (card ux-97, D96; screens `cmpx-find` and
 * `cmpx-replace`): the matches are drawn as decorations, never written into
 * the message, and Replace keeps the formatting of the text it replaces.
 * The quoted original in the body is searched too; the read-only frame of a
 * complex original is not part of the editor and is not.
 */

import { Extension, type Editor } from "@tiptap/core";
import { closeHistory } from "@tiptap/pm/history";
import type { Node as PMNode } from "@tiptap/pm/model";
import { Plugin, PluginKey, TextSelection, type EditorState, type Transaction } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import { findInText, stepMatch, type FindOptions } from "./findText.ts";

export interface FindState {
  query: string;
  options: FindOptions;
  matches: Array<{ from: number; to: number }>;
  index: number;
  decorations: DecorationSet;
}

export const findKey = new PluginKey<FindState>("nmFind");

const EMPTY: FindState = { query: "", options: { matchCase: false, wholeWords: false }, matches: [], index: 0, decorations: DecorationSet.empty };

/** Every match in the document; text in different paragraphs never forms one. */
export function matchesIn(doc: PMNode, query: string, options: FindOptions): Array<{ from: number; to: number }> {
  const out: Array<{ from: number; to: number }> = [];
  if (query === "") return out;
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    // One character per inline node, so an offset in the text is an offset in the block.
    let text = "";
    node.forEach((child) => (text += child.isText ? child.text! : "￼"));
    for (const [a, b] of findInText(text, query, options)) out.push({ from: pos + 1 + a, to: pos + 1 + b });
    return false;
  });
  return out;
}

function decorate(doc: PMNode, matches: FindState["matches"], index: number): DecorationSet {
  return DecorationSet.create(
    doc,
    matches.map((m, i) => Decoration.inline(m.from, m.to, { class: i === index ? "nm-find-match nm-find-current" : "nm-find-match" })),
  );
}

function withMatches(doc: PMNode, query: string, options: FindOptions, near: number | null): FindState {
  const matches = matchesIn(doc, query, options);
  let index = 0;
  if (near !== null) {
    const i = matches.findIndex((m) => m.from >= near);
    index = i < 0 ? 0 : i;
  }
  return { query, options, matches, index, decorations: decorate(doc, matches, index) };
}

type Meta = { query?: string; options?: FindOptions; index?: number; near?: number };

/** The find plugin of the composer. */
export const FindReplace = Extension.create({
  name: "nmFind",
  addProseMirrorPlugins() {
    return [
      new Plugin<FindState>({
        key: findKey,
        state: {
          init: () => EMPTY,
          apply(tr, prev, _old, state) {
            const meta = tr.getMeta(findKey) as Meta | undefined;
            if (meta) {
              const query = meta.query ?? prev.query;
              const options = meta.options ?? prev.options;
              const next = withMatches(state.doc, query, options, meta.near ?? (meta.index === undefined ? state.selection.from : null));
              if (meta.index !== undefined) {
                next.index = Math.max(0, Math.min(next.matches.length - 1, meta.index));
                next.decorations = decorate(state.doc, next.matches, next.index);
              }
              return next;
            }
            if (!tr.docChanged || prev.query === "") return prev;
            const current = prev.matches[prev.index];
            const near = current ? tr.mapping.map(current.from) : null;
            return withMatches(state.doc, prev.query, prev.options, near);
          },
        },
        props: {
          decorations: (state) => findKey.getState(state)?.decorations ?? DecorationSet.empty,
        },
      }),
    ];
  },
});

/** The find state of the editor. */
export function findState(state: EditorState): FindState {
  return findKey.getState(state) ?? EMPTY;
}

function scrollToCurrent(editor: Editor) {
  const m = findState(editor.state).matches[findState(editor.state).index];
  if (!m) return;
  const at = editor.view.domAtPos(m.from);
  const el = at.node instanceof Element ? at.node : at.node.parentElement;
  el?.closest(".nm-find-current, p, li, td, th, h1, h2, h3")?.scrollIntoView({ block: "nearest" });
}

/** Searches for `query`; the current match is the first at or after the cursor. */
export function setFind(editor: Editor, query: string, options: FindOptions): void {
  editor.view.dispatch(editor.state.tr.setMeta(findKey, { query, options } satisfies Meta));
  scrollToCurrent(editor);
}

/** Next (1) or previous (-1) match, going round. */
export function findStep(editor: Editor, step: 1 | -1): void {
  const s = findState(editor.state);
  if (s.matches.length === 0) return;
  editor.view.dispatch(editor.state.tr.setMeta(findKey, { index: stepMatch(s.index, s.matches.length, step) } satisfies Meta));
  scrollToCurrent(editor);
}

/** Replaces one match with `text`, keeping its formatting: the marks across the replaced text stay. */
function replaceIn(tr: Transaction, from: number, to: number, text: string) {
  if (text === "") tr.delete(from, to);
  else tr.insertText(text, from, to);
}

/** Replace: the current match, then the next one is current. */
export function replaceCurrent(editor: Editor, text: string): boolean {
  const s = findState(editor.state);
  const m = s.matches[s.index];
  if (!m) return false;
  const tr = editor.state.tr;
  replaceIn(tr, m.from, m.to, text);
  tr.setMeta(findKey, { near: m.from + text.length } satisfies Meta);
  editor.view.dispatch(closeHistory(tr));
  scrollToCurrent(editor);
  return true;
}

/** Replace all: every match in one step of Undo; returns how many were replaced. */
export function replaceAll(editor: Editor, text: string): number {
  const s = findState(editor.state);
  if (s.matches.length === 0) return 0;
  const tr = editor.state.tr;
  for (const m of [...s.matches].reverse()) replaceIn(tr, m.from, m.to, text);
  tr.setMeta(findKey, { near: 0 } satisfies Meta);
  editor.view.dispatch(closeHistory(tr));
  return s.matches.length;
}

/** Closes Find: the highlights go and the current match is selected, as Escape does in the screens. */
export function endFind(editor: Editor): void {
  const s = findState(editor.state);
  const m = s.matches[s.index];
  const tr = editor.state.tr.setMeta(findKey, { query: "" } satisfies Meta);
  if (m) tr.setSelection(TextSelection.create(tr.doc, m.from, m.to)).scrollIntoView();
  editor.view.dispatch(tr);
  editor.commands.focus();
}

/** The selected text, as the word to find when Find opens; empty for a selection across paragraphs. */
export function selectedQuery(editor: Editor): string {
  const { from, to, empty } = editor.state.selection;
  if (empty) return "";
  const text = editor.state.doc.textBetween(from, to, "\n");
  return text.includes("\n") ? "" : text;
}

/**
 * Where the quoted original begins in the body: the horizontal rule the core
 * puts before its From / Sent / To / Subject paragraph (card ux-91), or null.
 */
export function originalStart(doc: PMNode): number | null {
  let found: number | null = null;
  doc.forEach((node, offset, i) => {
    if (found !== null) return;
    const next = i + 1 < doc.childCount ? doc.child(i + 1) : null;
    if (node.type.name === "horizontalRule" && next && /^\s*From:/.test(next.textContent)) found = offset;
  });
  return found;
}

/**
 * The paragraphs Word count counts (screen `cmpx-word-count`): the selection
 * when there is one, otherwise the message without the signature and, unless
 * `includeOriginal`, without the quoted original.
 */
export function countedParagraphs(state: EditorState, signature: { from: number; to: number } | null, includeOriginal: boolean): string[] {
  const { from, to, empty } = state.selection;
  const out: string[] = [];
  const cut = includeOriginal ? null : originalStart(state.doc);
  state.doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    const end = pos + node.nodeSize;
    if (!empty) {
      if (end <= from || pos >= to) return false;
      out.push(state.doc.textBetween(Math.max(from, pos + 1), Math.min(to, end - 1), "\n", " "));
      return false;
    }
    if (cut !== null && pos >= cut) return false;
    if (signature && pos >= signature.from && end <= signature.to) return false;
    out.push(node.textBetween(0, node.content.size, "\n", " "));
    return false;
  });
  return out;
}
