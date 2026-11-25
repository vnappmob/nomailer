/**
 * The missing-attachment warning (card p4-22): does the new text of a draft
 * mention an attachment? English and Vietnamese words, matched as whole
 * words without regard to case; Vietnamese also without its diacritics,
 * since people often type without them. The quoted original is kept apart
 * in the draft and never looked at; quoted lines (`>`) are skipped. See
 * "Missing-attachment warning" in docs/02-architecture.md. Tested in
 * `ui/tests/smallItems.test.mjs`.
 */

/** Phrases, written in lower case; Vietnamese ones are also matched without diacritics. */
export const ATTACHMENT_WORDS: readonly string[] = [
  "attach",
  "attached",
  "attaching",
  "attachment",
  "attachments",
  "enclosed",
  "see the file",
  "đính kèm",
  "tệp đính kèm",
  "file đính kèm",
  "gửi kèm",
  "kèm theo",
];

/** Lower case, without diacritics (đ as d), spaces collapsed. */
export function fold(text: string): string {
  return text
    .toLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/đ/g, "d")
    .replace(/\s+/g, " ");
}

function escape(word: string): string {
  return word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

const PATTERNS: RegExp[] = [...new Set(ATTACHMENT_WORDS.map(fold))].map(
  // Whole words: no letter or digit on either side.
  (w) => new RegExp(`(^|[^\\p{L}\\p{N}])${escape(w).replace(/ /g, "\\s+")}($|[^\\p{L}\\p{N}])`, "u"),
);

/** The text without quoted lines (those starting with `>`). */
export function newText(text: string): string {
  return text
    .split(/\r?\n/)
    .filter((line) => !line.trimStart().startsWith(">"))
    .join("\n");
}

/** Whether `text` mentions an attachment. */
export function mentionsAttachment(text: string): boolean {
  const folded = fold(newText(text));
  return PATTERNS.some((p) => p.test(folded));
}

/**
 * Whether to ask before sending: nothing is attached, and the body, or the
 * subject of a message that is not a reply or forward, mentions an
 * attachment.
 */
export function shouldWarn(input: { body: string; subject: string; isReply: boolean; attachments: number }): boolean {
  if (input.attachments > 0) return false;
  return mentionsAttachment(input.body) || (!input.isReply && mentionsAttachment(input.subject));
}
