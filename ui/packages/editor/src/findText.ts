/**
 * Pure helpers of Find and Replace and Word count (card ux-97, D96). No
 * DOM and no editor, so the Node test runner checks them.
 */

export interface FindOptions {
  /** Aa: upper and lower case must match. */
  matchCase: boolean;
  /** Whole words: the match may not start or end inside a word. */
  wholeWords: boolean;
}

const WORD = /[\p{L}\p{N}_]/u;

/**
 * Where `query` occurs in `text`, as `[start, end)` offsets, without
 * overlaps. With Whole words, a match must not touch a letter, digit or
 * underscore on either side.
 */
export function findInText(text: string, query: string, options: FindOptions): Array<[number, number]> {
  if (query === "") return [];
  const hay = options.matchCase ? text : text.toLocaleLowerCase();
  const needle = options.matchCase ? query : query.toLocaleLowerCase();
  // Lower-casing can change the length of some characters; then offsets would
  // not map back, so such text is searched as it is.
  const same = hay.length === text.length && needle.length === query.length;
  const h = same ? hay : text;
  const n = same ? needle : query;
  const out: Array<[number, number]> = [];
  let from = 0;
  while (from <= h.length - n.length) {
    const at = h.indexOf(n, from);
    if (at < 0) break;
    const end = at + n.length;
    const before = at > 0 ? text[at - 1]! : "";
    const after = end < text.length ? text[end]! : "";
    if (!options.wholeWords || (!WORD.test(before) && !WORD.test(after))) {
      out.push([at, end]);
      from = end;
    } else {
      from = at + 1;
    }
  }
  return out;
}

/** "2 of 5", "No results", or nothing while the field is empty. */
export function matchLabel(current: number, total: number, query: string): string {
  if (query === "") return "";
  if (total === 0) return "No results";
  return `${current + 1} of ${total}`;
}

/** The next match after `index`, going round; `step` is 1 or -1. */
export function stepMatch(index: number, total: number, step: 1 | -1): number {
  if (total === 0) return 0;
  return (index + step + total) % total;
}

export interface WordCount {
  words: number;
  /** Characters without spaces, tabs and line breaks. */
  charactersNoSpaces: number;
  /** Characters with spaces; line breaks between paragraphs are not counted. */
  characters: number;
  /** Paragraphs with text. */
  paragraphs: number;
}

interface SegmenterLike {
  segment(text: string): Iterable<{ isWordLike?: boolean }>;
}

/** The words of a text: the platform's word segmenter where there is one, else runs of letters and digits. */
function countWords(text: string, segmenter: SegmenterLike | null): number {
  if (segmenter) {
    let n = 0;
    for (const s of segmenter.segment(text)) if (s.isWordLike) n += 1;
    return n;
  }
  // A number keeps its separators: 42,000,000 is one word, as with the segmenter.
  return text.match(/[\p{L}\p{N}](?:[\p{L}\p{N}'’_-]|[.,](?=\p{N}))*/gu)?.length ?? 0;
}

/** Characters as people count them: a letter with its accents is one. */
function graphemes(text: string): number {
  const Seg = (Intl as unknown as { Segmenter?: new (l?: string, o?: object) => SegmenterLike }).Segmenter;
  if (!Seg) return [...text].length;
  let n = 0;
  for (const _ of new Seg(undefined, { granularity: "grapheme" }).segment(text)) n += 1;
  return n;
}

/**
 * Counts the words and characters of paragraphs (screen `cmpx-word-count`),
 * as Word does: words by the platform's word rules (`Intl.Segmenter`), with
 * a fallback for runtimes without it.
 */
export function countParagraphs(paragraphs: readonly string[], segmenter: SegmenterLike | null = defaultSegmenter()): WordCount {
  const filled = paragraphs.filter((p) => p.trim() !== "");
  let words = 0;
  let characters = 0;
  let noSpaces = 0;
  for (const p of filled) {
    words += countWords(p, segmenter);
    characters += graphemes(p);
    noSpaces += graphemes(p.replace(/\s+/gu, ""));
  }
  return { words, charactersNoSpaces: noSpaces, characters, paragraphs: filled.length };
}

function defaultSegmenter(): SegmenterLike | null {
  const Seg = (Intl as unknown as { Segmenter?: new (l?: string, o?: object) => SegmenterLike }).Segmenter;
  return Seg ? new Seg(undefined, { granularity: "word" }) : null;
}
