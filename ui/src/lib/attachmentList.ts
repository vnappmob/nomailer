import type { Attachment, SaveAllResult } from "../bridge/types.ts";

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

/** Whether the strip offers "Save all…": two or more of the chips shown. */
export function canSaveAll(listed: Attachment[]): boolean {
  return listed.length >= 2;
}

const plural = (n: number) => (n === 1 ? "1 attachment" : `${n} attachments`);

/** The status line while "Save all…" works. */
export function savingAllText(count: number): string {
  return `Saving ${plural(count)}…`;
}

/** The status line after "Save all…" (card ux-26); `asked` is how many attachments were requested. */
export function saveAllNotice(result: SaveAllResult, asked: number): string {
  const where = result.folder === null ? "" : ` to ${result.folder}`;
  const verb = result.folder === null ? "Downloaded" : "Saved";
  if (result.failed.length === 0) return `${verb} ${plural(result.saved)}${where}.`;
  const not = `Not saved: ${result.failed.map((f) => `${f.name} (${f.reason.replace(/\.$/, "")})`).join("; ")}.`;
  if (result.saved === 0) return `Could not save ${plural(asked)}${where}. ${not}`;
  return `${verb} ${result.saved} of ${asked} attachments${where}. ${not}`;
}
