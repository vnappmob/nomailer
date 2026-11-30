/**
 * Folders the user creates on an account whose folders are on this computer
 * (POP3; card p6-03, D74): the New folder dialog's checks and places, the
 * wording of Delete folder and delete for good, the rules that file into a
 * folder, and the rule editor's folder list. Pure functions; the approved
 * screens are mail-pop-folder-menu, mail-pop-new-folder,
 * settings-rule-pop-folder, mail-pop-delete-folder and
 * mail-pop-delete-forever. See "Folders created by the user on POP3
 * accounts" in the architecture document.
 */

import type { Mailbox, MailboxRole, Rule, Rules } from "../bridge";

/** The [?] of "On this computer only" in the New folder dialog. */
export const LOCAL_FOLDER_HELP =
  "This is a POP account, so its folders and the mail in them are kept on this computer only. They do not appear in webmail or on other devices.";

/** OK in the rule form while the rule's folder is not found. */
export const CHOOSE_FOLDER = "Choose a folder for this rule.";

/** A place a new folder can go: a folder of the account, or the top level (`id` null). */
export interface FolderPlace {
  id: number | null;
  label: string;
  depth: number;
}

/** Folders "On this computer" (card ux-41) take no new folders and are not offered. */
function own(mailboxes: readonly Mailbox[]): Mailbox[] {
  return mailboxes.filter((m) => !m.local);
}

/** The account's folders as a tree, parents first, siblings by name, with their depth. */
export function treeOrder(mailboxes: readonly Mailbox[]): { mailbox: Mailbox; depth: number }[] {
  const list = own(mailboxes);
  const ids = new Set(list.map((m) => m.id));
  const out: { mailbox: Mailbox; depth: number }[] = [];
  const children = (parent: number | null) =>
    list
      .filter((m) => (m.parentId !== null && ids.has(m.parentId) ? m.parentId : null) === parent)
      .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
  const walk = (parent: number | null, depth: number) => {
    if (depth > 32) return;
    for (const m of children(parent)) {
      out.push({ mailbox: m, depth });
      walk(m.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

/** "Put it in": the top level of the account, then its folders as a tree. */
export function newFolderPlaces(accountName: string, mailboxes: readonly Mailbox[]): FolderPlace[] {
  return [
    { id: null, label: `${accountName} · top level`, depth: 0 },
    ...treeOrder(mailboxes).map(({ mailbox, depth }) => ({ id: mailbox.id, label: mailbox.name, depth: depth + 1 })),
  ];
}

/** Rules name a folder by its path joined with "/", so a name with "/" could match a nested folder. */
export const POP_FOLDER_SLASH = "A folder on this computer can't have “/” in its name, because rules use it between folder names.";

/** Why a new folder's name cannot be used under `parentId`, or null. */
export function newFolderProblem(name: string, parentId: number | null, mailboxes: readonly Mailbox[]): string | null {
  const trimmed = name.trim();
  if (trimmed === "") return "Enter a name for the folder.";
  // eslint-disable-next-line no-control-regex
  if ([...trimmed].length > 255 || /[\u0000-\u001f\u007f]/.test(trimmed)) {
    return "That folder name is not valid. Use up to 255 characters without control characters.";
  }
  if (trimmed.includes("/")) return POP_FOLDER_SLASH;
  const lower = trimmed.toLowerCase();
  const taken = mailboxes.find((m) => m.parentId === parentId && m.name.toLowerCase() === lower);
  return taken ? `There is already a folder named “${taken.name}” here.` : null;
}

/** A folder's path as rules name it: the names from the top down, joined by `separator`. */
export function folderPath(mailboxes: readonly Mailbox[], id: number, separator = "/"): string | null {
  const names: string[] = [];
  let at = mailboxes.find((m) => m.id === id);
  while (at && names.length < 32) {
    names.unshift(at.name);
    const parent = at.parentId;
    at = parent === null ? undefined : mailboxes.find((m) => m.id === parent);
  }
  return names.length === 0 ? null : names.join(separator);
}

/** The names of the rules that move mail into the folder at `path`, or a folder under it. */
export function rulesInto(rules: Rules | null, path: string, separator = "/"): string[] {
  if (!rules?.local) return [];
  return rules.rows
    .filter((r) => r.rule?.action === "move" && (r.rule.folder === path || r.rule.folder.startsWith(path + separator)))
    .map((r) => r.name);
}

const count = (n: number, one: string, many: string) => (n === 1 ? `1 ${one}` : `${n.toLocaleString("en")} ${many}`);

/** The notice of Delete folder when local rules file into the folder (mail-pop-delete-folder). */
export function rulesNotice(names: readonly string[]): string | null {
  if (names.length === 0) return null;
  const lead = names.length === 1 ? `The rule “${names[0]}” files` : `${names.length} rules file`;
  return `${lead} mail into this folder. Until you choose another folder, that mail stays in the Inbox.`;
}

/** Delete folder… on such an account, into Deleted Items. */
export function popDeleteQuestion(name: string, messages: number): { title: string; text: string; action: string } {
  const what = messages === 0 ? "The folder moves" : `The folder and its ${count(messages, "message", "messages")} move`;
  return {
    title: `Delete folder “${name}”?`,
    text: `${what} to Deleted Items. You can move it back from there.`,
    action: "Delete",
  };
}

function goneText(messages: number, subfolders: readonly string[]): string {
  const mail = messages === 0 ? null : messages === 1 ? "Its message" : `Its ${messages.toLocaleString("en")} messages`;
  const folders =
    subfolders.length === 0
      ? null
      : subfolders.length === 1
        ? `the folder “${subfolders[0]}” in it`
        : `the ${subfolders.length} folders in it`;
  if (mail && folders) return `${mail} and ${folders} are deleted from this computer.`;
  if (mail) return `${mail} ${messages === 1 ? "is" : "are"} deleted from this computer.`;
  if (folders) return `${folders.charAt(0).toUpperCase()}${folders.slice(1)} ${subfolders.length === 1 ? "is" : "are"} deleted from this computer.`;
  return "The folder is deleted from this computer.";
}

/** What the server sentence says (D74): copies left there go too, or there are none. */
function serverText(leavesOnServer: boolean): string {
  return leavesOnServer ? "Copies left on the mail server are deleted too." : "They are no longer on the mail server.";
}

/** Delete for good on such an account (mail-pop-delete-forever). */
export function popForeverQuestion(
  name: string,
  messages: number,
  subfolders: readonly string[],
  leavesOnServer: boolean,
): { title: string; text: string; warning: string; action: string } {
  return {
    title: `Delete “${name}” for good?`,
    text: `${goneText(messages, subfolders)} ${serverText(leavesOnServer)}`,
    warning: "This can’t be undone.",
    action: "Delete for good",
  };
}

/** Empty folder… on Deleted Items or Junk of such an account: the same sentence about everything in it. */
export function popEmptyQuestion(
  name: string,
  messages: number,
  subfolders: number,
  leavesOnServer: boolean,
): { title: string; text: string; warning: string; action: string } {
  const parts = [
    messages > 0 ? count(messages, "message", "messages") : null,
    subfolders > 0 ? count(subfolders, "folder", "folders") : null,
  ].filter((p): p is string => p !== null);
  const what = parts.length === 0 ? "Everything" : `The ${parts.join(" and ")}`;
  return {
    title: `Empty ${name}?`,
    text: `${what} in ${name} ${parts.length === 0 ? "is" : messages + subfolders === 1 ? "is" : "are"} deleted from this computer. ${serverText(leavesOnServer)}`,
    warning: "This can’t be undone.",
    action: "Delete for good",
  };
}

/** One entry of the rule editor's folder list. */
export interface PickerEntry {
  kind: "folder" | "separator" | "new";
  /** The folder's path, as the rule stores it. */
  value: string;
  label: string;
  depth: number;
}

/**
 * The rule editor's folder list for local rules (settings-rule-pop-folder):
 * the standard folders without Drafts, a separator, the folders the user
 * made as a tree, a separator and "New folder…". Without roles (an older
 * shell) the folders are listed as they come.
 */
export function rulePicker(
  folders: readonly string[],
  roles: readonly (MailboxRole | null)[] | undefined,
  separator = "/",
): PickerEntry[] {
  if (!roles || roles.length !== folders.length) {
    return folders.map((f) => ({ kind: "folder", value: f, label: f, depth: 0 }));
  }
  const ORDER: MailboxRole[] = ["inbox", "sent", "archive", "junk", "trash"];
  const standard = folders
    .map((f, i) => ({ f, role: roles[i] ?? null }))
    .filter((x): x is { f: string; role: MailboxRole } => x.role !== null && x.role !== "drafts")
    .sort((a, b) => ORDER.indexOf(a.role) - ORDER.indexOf(b.role));
  const isStandard = new Set(folders.filter((_, i) => roles[i] !== null));
  const mine = folders
    .filter((f) => !isStandard.has(f))
    .sort((a, b) => {
      const pa = a.split(separator);
      const pb = b.split(separator);
      for (let i = 0; i < Math.min(pa.length, pb.length); i++) {
        const c = pa[i]!.localeCompare(pb[i]!, undefined, { sensitivity: "base" });
        if (c !== 0) return c;
      }
      return pa.length - pb.length;
    });
  const out: PickerEntry[] = standard.map(({ f }) => ({ kind: "folder", value: f, label: f, depth: 0 }));
  if (mine.length > 0) {
    out.push({ kind: "separator", value: "", label: "", depth: 0 });
    for (const f of mine) {
      const parts = f.split(separator);
      out.push({ kind: "folder", value: f, label: parts[parts.length - 1] ?? f, depth: parts.length - 1 });
    }
  }
  out.push({ kind: "separator", value: "", label: "", depth: 0 });
  out.push({ kind: "new", value: "", label: "New folder…", depth: 0 });
  return out;
}

/** A local rule that moves mail into a folder the account does not have ("Folder not found"). */
export function folderNotFound(rule: Rule | null | undefined, rules: Pick<Rules, "local" | "folders">): boolean {
  return !!rule && rules.local && rule.action === "move" && rule.folder !== "" && !rules.folders.includes(rule.folder);
}
