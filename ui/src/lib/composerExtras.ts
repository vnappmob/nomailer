/**
 * Pure rules behind three small parts of the composer (card ux-96): when
 * Discard asks first, what the Signature menu lists and how a signature is
 * replaced in the body, and which attachment of a draft can go into the
 * body. Screens `cmp-discard-confirm`, `cmp-signature-menu`,
 * `cmp-attach-preview` and `cmp-attach-picture`. Tested in
 * `ui/tests/composerExtras.test.mjs`.
 */
import type { Identity } from "../bridge";
import type { FromGroup } from "./fromAccounts.ts";
import { signatureFor } from "./signatureContent.ts";

/** The smallest shape of an editor node these rules need. */
export interface Node {
  type?: string;
  content?: unknown[];
  [key: string]: unknown;
}

/** What the Discard dialog says (screen `cmp-discard-confirm`). */
export const DISCARD = {
  title: "Discard this draft?",
  text: "The message is deleted from Drafts. You can't undo this.",
  action: "Discard",
};

/** The fields of a draft that Discard compares, taken when the composer opens and again at Discard. */
export interface DraftSnapshot {
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  /** Attachments, including those still being added. */
  attachments: number;
  body: Node[];
}

const isEmptyParagraph = (n: Node) => n.type === "paragraph" && (n.content?.length ?? 0) === 0;

/** The index where `run` starts in `nodes` as consecutive equal nodes, or -1. */
function runAt(nodes: Node[], run: Node[]): number {
  if (run.length === 0) return -1;
  const wanted = run.map((n) => JSON.stringify(n));
  const have = nodes.map((n) => JSON.stringify(n));
  for (let i = 0; i + wanted.length <= have.length; i++) {
    if (wanted.every((w, k) => w === have[i + k])) return i;
  }
  return -1;
}

/** The body without the signature the composer inserted and without empty lines. */
export function typedBody(body: Node[], signature: Node[] | null): Node[] {
  const at = signature === null ? -1 : runAt(body, signature);
  const rest = at < 0 || signature === null ? body : [...body.slice(0, at), ...body.slice(at + signature.length)];
  return rest.filter((n) => !isEmptyParagraph(n));
}

/**
 * True when Discard must ask: the draft holds something the user added.
 * A draft the composer opened and nobody changed is discarded without a
 * question. A fresh draft (new, or the start of a reply or forward) is
 * compared with how it opened, so the recipients, subject, original and
 * signature a reply starts with do not count; a draft saved earlier counts
 * as content as soon as it holds any.
 */
export function needsDiscardConfirm(args: {
  fresh: boolean;
  initial: DraftSnapshot;
  now: DraftSnapshot;
  initialSignature: Node[] | null;
  signature: Node[] | null;
}): boolean {
  const { fresh, initial, now } = args;
  const typed = typedBody(now.body, args.signature);
  if (!fresh) {
    return typed.length > 0 || [now.to, now.cc, now.bcc, now.subject].some((t) => t.trim() !== "") || now.attachments > 0;
  }
  const changed =
    now.to !== initial.to ||
    now.cc !== initial.cc ||
    now.bcc !== initial.bcc ||
    now.subject !== initial.subject ||
    now.attachments > initial.attachments;
  return changed || JSON.stringify(typed) !== JSON.stringify(typedBody(initial.body, args.initialSignature));
}

/** One line of the Signature menu. */
export interface SignatureChoice {
  /** `new` and `reply` of the sending address, `identity:<id>` of another, `none`. */
  key: string;
  label: string;
  /** The signature's sanitized HTML; empty for "No signature". */
  html: string;
  disabled: boolean;
}

export interface SignatureMenuModel {
  /** The sending address, the heading of the first group. */
  address: string;
  own: SignatureChoice[];
  others: SignatureChoice[];
  none: SignatureChoice;
}

/**
 * The menu, from the signatures that exist (no new data): the two of the
 * sending address, the new-message signature of every other address that
 * has one, and No signature.
 */
export function signatureMenu(groups: FromGroup[], identityId: number | null, legacyNewOnly: boolean): SignatureMenuModel {
  const all = groups.flatMap((g) => g.identities);
  const mine: Identity | undefined = all.find((i) => i.id === identityId);
  const own: SignatureChoice[] = mine
    ? [
        { key: "new", label: "For new messages", html: signatureFor(mine, false, legacyNewOnly), disabled: false },
        { key: "reply", label: "For replies and forwards", html: signatureFor(mine, true, legacyNewOnly), disabled: false },
      ].map((c) => ({ ...c, disabled: c.html.trim() === "" }))
    : [];
  const others = all
    .filter((i) => i.id !== identityId && i.htmlSignature.trim() !== "")
    .map((i) => ({ key: `identity:${i.id}`, label: i.name?.trim() || i.email, html: i.htmlSignature, disabled: false }));
  return { address: mine?.email ?? "", own, others, none: { key: "none", label: "No signature", html: "", disabled: false } };
}

/**
 * The key of the choice that matches the signature now in the message, for
 * the check mark: the signature the composer inserted came from the sending
 * address's new or reply choice, or a pick of the menu.
 */
export function currentChoice(picked: string | null, isReply: boolean, hasSignature: boolean): string {
  if (!hasSignature) return "none";
  return picked ?? (isReply ? "reply" : "new");
}

/** Positions of a run of top-level nodes in a document whose nodes have the given sizes. */
export function runRange(sizes: number[], at: number, length: number): { from: number; to: number } {
  const before = sizes.slice(0, at).reduce((a, b) => a + b, 0);
  const inside = sizes.slice(at, at + length).reduce((a, b) => a + b, 0);
  return { from: before, to: before + inside };
}

/** True for an attachment the Signature-style "Show in message" can place in the body. */
export function canShowInMessage(contentType: string, name: string): boolean {
  const type = contentType.split(";")[0]?.trim().toLowerCase() ?? "";
  if (["image/png", "image/jpeg", "image/gif", "image/webp"].includes(type)) return true;
  if (type === "" || type === "application/octet-stream") return /\.(png|jpe?g|gif|webp)$/i.test(name);
  return false;
}

/** The MIME type to give a picture's `data:` URL: the stated one, or the one the name gives. */
export function pictureTypeOf(contentType: string, name: string): string {
  const type = contentType.split(";")[0]?.trim().toLowerCase() ?? "";
  if (type.startsWith("image/")) return type;
  const ext = name.slice(name.lastIndexOf(".") + 1).toLowerCase();
  return ext === "png" ? "image/png" : ext === "gif" ? "image/gif" : ext === "webp" ? "image/webp" : "image/jpeg";
}
