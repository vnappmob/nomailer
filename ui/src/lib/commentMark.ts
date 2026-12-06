/**
 * Marking the user's own text inside the original of a reply or forward
 * (card ux-93; D89 left it to this card). Settings, Compose: "Mark my
 * comments with" puts the author's name in brackets at the start of each
 * comment, and "Colour of my comments" colours it. Pure helpers; the
 * composer applies them.
 */

import { parseColour } from "./composeDefaults.ts";

/** Outlook's blue, the default colour of a comment. */
export const COMMENT_BLUE = "#0070c0";

export interface CommentPrefs {
  /** Put the name at the start of a comment; off by default, as in Outlook classic. */
  mark: boolean;
  /** The name to show; empty for the display name of the sending identity. */
  name: string;
  /** The colour of comments; `null` is Automatic, which leaves them as they are. */
  colour: string | null;
}

export const DEFAULT_COMMENT: Readonly<CommentPrefs> = { mark: false, name: "", colour: COMMENT_BLUE };

/** A stored colour: absent is blue, "null" is Automatic, anything else must be an offered colour. */
export function parseCommentColour(raw: string | null): string | null {
  if (raw === null) return COMMENT_BLUE;
  if (raw === "null") return null;
  return parseColour(raw) ?? COMMENT_BLUE;
}

/** The name to put in front of a comment, or "" for none. Brackets and line breaks never come from the name. */
export function commentLabel(prefs: CommentPrefs, identityName: string | null): string {
  if (!prefs.mark) return "";
  const name = (prefs.name.trim() || identityName?.trim() || "").replace(/[[\]\r\n]+/g, " ").trim();
  return name === "" ? "" : `[${name}] `;
}

/** The text a comment starts with when `typed` is its first character, and the colour to give it. */
export function commentStart(
  prefs: CommentPrefs,
  identityName: string | null,
  typed: string,
): { text: string; colour: string | null } {
  return { text: commentLabel(prefs, identityName) + typed, colour: prefs.colour };
}

/** True when there is anything to do: a colour or a name. */
export function marksComments(prefs: CommentPrefs): boolean {
  return prefs.colour !== null || prefs.mark;
}
