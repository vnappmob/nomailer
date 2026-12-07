/**
 * The original of a reply or forward in the body (card ux-91, D89). The
 * core puts it into a new draft's body, starting with a horizontal rule and
 * the From / Sent / To / Cc / Subject paragraph; these helpers decide where
 * the cursor and the signature go when the composer opens such a draft.
 */

/** The smallest shape of an editor node these helpers need. */
export interface BlockNode {
  type?: string;
  [key: string]: unknown;
}

/**
 * True when a draft's body is the core's untouched start of a reply or
 * forward: the original's block and nothing above it. The composer then adds
 * an empty line and the signature above the block.
 */
export function startsWithOriginal(bodyHtml: string): boolean {
  return /^\s*<hr[\s/>]/i.test(bodyHtml);
}

/**
 * The nodes a fresh draft opens with: an empty paragraph for the cursor, the
 * signature, then what the body already holds (the original's block of a
 * reply or forward, or nothing).
 */
export function freshNodes<T extends BlockNode>(signature: T[], body: T[]): (T | { type: "paragraph" })[] {
  const only = body.length === 1 ? body[0] : undefined;
  const rest = only !== undefined && isEmptyParagraph(only) ? [] : body;
  return [{ type: "paragraph" }, ...signature, ...rest];
}

function isEmptyParagraph(node: BlockNode): boolean {
  return node.type === "paragraph" && !("content" in node && Array.isArray(node.content) && node.content.length > 0);
}

/** What the "Edit original" dialog says (screen `cmp-reply-complex-edit`). */
export const EDIT_ORIGINAL = {
  title: "Edit the original message?",
  text:
    "The editor can't keep the layout of this message. Columns, background colours and some pictures may move " +
    "or be lost, and the recipients see the changed version. You can't switch back.",
  action: "Edit original",
} as const;

/** The line at the head of the read-only frame (screen `cmp-reply-complex-frame`). */
export const FRAME_NOTE = "The original keeps its layout and is sent as it is. Editing it may change the layout.";
