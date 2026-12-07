/**
 * The default font of new messages, replies and forwards (card ux-93,
 * D91). Pure helpers: the choices Settings offers, reading them from the
 * preferences, and writing the default into the body that is sent. See
 * "Default compose font" in docs/02-architecture.md.
 *
 * The default is "System font" at 11 pt, in the automatic text colour. That
 * default is not written into the outgoing HTML at all: the recipient's
 * reader shows its own font, as before this card. A font, size or colour
 * the user picked is written on the text that has none of its own, as the
 * `span` styles the core's sanitizer keeps (`sanitize_composed`).
 */

import { FONT_FAMILIES } from "@nomailer/editor/format";
import { TEXT_COLOURS } from "./signatureContent.ts";

/**
 * The system font as a font list, for a message whose default is another
 * font but whose author picked "System font" for some text. Names with
 * letters, digits, spaces, hyphens, quotes and commas only, which the
 * sanitizer keeps.
 */
export const SYSTEM_FONT_STACK = "-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif";

/** The size, in points, that counts as "the default" (Outlook's default size). */
export const DEFAULT_SIZE_PT = 11;

/** Sizes Settings offers, in points. */
export const COMPOSE_SIZES: readonly number[] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36];

/** A font, size and text colour. `family` and `colour` are `null` for "System font" and "Automatic". */
export interface ComposeFont {
  family: string | null;
  size: number;
  colour: string | null;
}

export const DEFAULT_COMPOSE_FONT: Readonly<ComposeFont> = { family: null, size: DEFAULT_SIZE_PT, colour: null };

/** A stored font; anything that is not one of the offered fonts is the system font. */
export function parseFamily(raw: string | null): string | null {
  return FONT_FAMILIES.some((f) => f.value !== null && f.value === raw) ? raw : null;
}

/** A stored size; anything that is not one of the offered sizes is the default size. */
export function parseSize(raw: string | null): number {
  const n = raw === null ? Number.NaN : Number(raw);
  return COMPOSE_SIZES.includes(n) ? n : DEFAULT_SIZE_PT;
}

/** A stored colour; anything that is not one of the offered colours is Automatic. */
export function parseColour(raw: string | null): string | null {
  return TEXT_COLOURS.some((c) => c.value === raw) ? raw : null;
}

/** True when nothing differs from the default, so nothing is written into the message. */
export function isDefaultFont(font: ComposeFont): boolean {
  return font.family === null && font.size === DEFAULT_SIZE_PT && font.colour === null;
}

/** The font for a new message, or for a reply or forward. */
export function fontFor(
  prefs: { composeFont: ComposeFont; replyOwn: boolean; replyFont: ComposeFont },
  isReply: boolean,
): ComposeFont {
  return isReply && prefs.replyOwn ? prefs.replyFont : prefs.composeFont;
}

/**
 * The CSS custom properties the editor reads; only what differs from the
 * default, so the default editor looks as it always did.
 */
export function editorVars(font: ComposeFont): string {
  const vars: string[] = [];
  if (font.family !== null) vars.push(`--compose-font: ${font.family}`);
  if (font.size !== DEFAULT_SIZE_PT || font.family !== null) vars.push(`--compose-size: ${font.size}pt`);
  if (font.colour !== null) vars.push(`--compose-colour: ${font.colour}`);
  return vars.join("; ");
}

/** The smallest shape of an editor node these helpers need. */
export interface DocNode {
  type?: string;
  text?: string;
  marks?: { type: string; attrs?: Record<string, unknown> }[];
  content?: DocNode[];
  [key: string]: unknown;
}

/**
 * Writes the default font on the text above the original of a reply or
 * forward (the first horizontal rule, card ux-91): text with no font, size
 * or colour of its own gets the missing ones in a `textStyle` mark, the
 * mark the toolbar writes. The original and its header block keep their own
 * formatting. Headings keep their own size and font. Text the author styled
 * is never changed, and a default that is the default writes nothing.
 */
export function withDefaultFont<T extends DocNode>(content: readonly T[], font: ComposeFont): T[] {
  const want = {
    fontFamily: font.family,
    fontSize: font.size !== DEFAULT_SIZE_PT || font.family !== null ? `${font.size}pt` : null,
    color: font.colour,
  };
  if (want.fontFamily === null && want.fontSize === null && want.color === null) return [...content];
  const rule = content.findIndex((n) => n.type === "horizontalRule");
  const own = rule < 0 ? content.length : rule;
  return content.map((node, i) => (i < own ? style(node, want) : node));
}

type Want = { fontFamily: string | null; fontSize: string | null; color: string | null };

function style<T extends DocNode>(node: T, want: Want): T {
  if (node.type === "heading") return node;
  if (node.type === "text") {
    const marks = node.marks ?? [];
    const at = marks.findIndex((m) => m.type === "textStyle");
    const have = (at >= 0 ? marks[at]?.attrs : undefined) ?? {};
    const attrs = {
      color: null,
      fontSize: null,
      fontFamily: null,
      backgroundColor: null,
      ...have,
    } as Record<string, unknown>;
    attrs.fontFamily ??= want.fontFamily;
    attrs.fontSize ??= want.fontSize;
    attrs.color ??= want.color;
    const mark = { type: "textStyle", attrs };
    return { ...node, marks: at >= 0 ? marks.map((m, i) => (i === at ? mark : m)) : [...marks, mark] };
  }
  if (!node.content) return node;
  return { ...node, content: node.content.map((c) => style(c, want)) };
}
