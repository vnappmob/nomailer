import type { Attachment } from "../bridge/types.ts";

/**
 * The attachment chips under a message's header (card p4-18): pictures the
 * body shows are left out, as Outlook does, unless the reader asked for them.
 */
export function listedAttachments(all: Attachment[], showPictures: boolean): Attachment[] {
  return showPictures ? all : all.filter((a) => !a.shownInBody);
}

/** How many of the attachments are pictures shown in the body. */
export function bodyPictureCount(all: Attachment[]): number {
  return all.filter((a) => a.shownInBody).length;
}

/** The label of the button that shows or hides them; `null` when there are none. */
export function bodyPictureToggle(count: number, shown: boolean): string | null {
  if (count === 0) return null;
  if (shown) return "Hide pictures in the message";
  return count === 1 ? "1 picture in the message" : `${count} pictures in the message`;
}
