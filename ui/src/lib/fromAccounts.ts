import type { Account, Address, Identity } from "../bridge";
import { mailAccounts } from "./subscriptions.ts";

/**
 * The From choices of the composer (card ux-10): the identities of every
 * account, grouped by account in the order of the account list. Choosing an
 * identity of another account moves the draft there; see "Sending from
 * another account" in docs/02-architecture.md.
 */
export interface FromGroup {
  accountId: number;
  accountName: string;
  identities: Identity[];
  /** The account's organization turned sending from mail apps off (card ux-62). */
  sendingOff?: boolean;
  /**
   * Send on behalf of the owners of linked accounts reached through this
   * account (card p4-16): the message goes out from this account's identity
   * with the owner as From.
   */
  onBehalf?: OnBehalf[];
}

/** A linked account whose owner the user can send on behalf of. */
export interface OnBehalf {
  linkedAccountId: number;
  owner: Address;
}

/** What loading the choices needs from the bridge. */
export interface FromSource {
  listAccounts(): Promise<Account[]>;
  listIdentities(accountId: number): Promise<Identity[]>;
}

/**
 * Lists the From choices. The draft's own account is always asked, even if
 * the account list cannot be read; an account whose identities cannot be
 * read, or that has none yet, is left out rather than failing the composer.
 */
export async function loadFromGroups(source: FromSource, draftAccountId: number): Promise<FromGroup[]> {
  let accounts: Pick<Account, "id" | "name" | "parentId" | "ownerEmail" | "sendOnBehalf" | "mail" | "sendingOff">[];
  try {
    // An account without mail (D59) has no identities and is not asked.
    accounts = mailAccounts(await source.listAccounts());
  } catch {
    accounts = [];
  }
  if (!accounts.some((a) => a.id === draftAccountId)) accounts = [{ id: draftAccountId, name: "" }, ...accounts];
  const groups = await Promise.all(
    accounts.map(async (a): Promise<FromGroup | null> => {
      try {
        const identities = await source.listIdentities(a.id);
        return identities.length > 0
          ? { accountId: a.id, accountName: a.name, identities, ...(a.sendingOff ? { sendingOff: true } : {}) }
          : null;
      } catch (e) {
        // The composer cannot work without its own account's addresses.
        if (a.id === draftAccountId) throw e;
        return null;
      }
    }),
  );
  const found = groups.filter((g): g is FromGroup => g !== null);
  for (const linked of accounts) {
    // Only owners who allow it (the core checks it again when saving).
    if (linked.parentId == null || !linked.ownerEmail || !linked.sendOnBehalf) continue;
    const parent = found.find((g) => g.accountId === linked.parentId);
    if (!parent) continue;
    const owner: Address = {
      name: linked.name && linked.name !== linked.ownerEmail ? linked.name : null,
      email: linked.ownerEmail,
    };
    parent.onBehalf = [...(parent.onBehalf ?? []), { linkedAccountId: linked.id, owner }];
  }
  return found;
}

/** Every on-behalf choice, with the account it is sent through. */
export function allOnBehalf(groups: FromGroup[]): { accountId: number; choice: OnBehalf }[] {
  return groups.flatMap((g) => (g.onBehalf ?? []).map((choice) => ({ accountId: g.accountId, choice })));
}

/**
 * The value of a From option: `i:<identity>` for an identity, `b:<linked
 * account>` for sending on behalf of that account's owner.
 */
export function fromKey(identityId: number | null, onBehalf: Address | null, groups: FromGroup[]): string {
  if (onBehalf) {
    const hit = allOnBehalf(groups).find((o) => o.choice.owner.email.toLowerCase() === onBehalf.email.toLowerCase());
    if (hit) return `b:${hit.choice.linkedAccountId}`;
  }
  return identityId === null ? "" : `i:${identityId}`;
}

/**
 * What choosing the From option `key` means: the identity to send with and
 * the address to send on behalf of. On behalf keeps the current identity
 * when it belongs to the account the message goes through, else takes that
 * account's first identity.
 */
export function chooseFrom(
  key: string,
  groups: FromGroup[],
  currentIdentity: number | null,
): { identityId: number | null; onBehalfOf: Address | null } {
  if (key.startsWith("b:")) {
    const id = Number(key.slice(2));
    const hit = allOnBehalf(groups).find((o) => o.choice.linkedAccountId === id);
    if (!hit) return { identityId: currentIdentity, onBehalfOf: null };
    const group = groups.find((g) => g.accountId === hit.accountId);
    const keep = group?.identities.some((i) => i.id === currentIdentity) ? currentIdentity : null;
    return { identityId: keep ?? group?.identities[0]?.id ?? null, onBehalfOf: hit.choice.owner };
  }
  const id = Number(key.slice(2));
  return { identityId: Number.isFinite(id) && key.startsWith("i:") ? id : currentIdentity, onBehalfOf: null };
}

/** The line under From when sending on behalf: what recipients see. */
export function onBehalfNote(identity: Pick<Identity, "name" | "email"> | undefined, owner: Address): string {
  const you = identity ? identity.name || identity.email : "you";
  return `Recipients see: ${you} on behalf of ${owner.name || owner.email}.`;
}

/** Every identity, in the order shown. */
export function allIdentities(groups: FromGroup[]): Identity[] {
  return groups.flatMap((g) => g.identities);
}

/** The account an identity belongs to, or null if it is not offered. */
export function accountOf(groups: FromGroup[], identityId: number | null): number | null {
  if (identityId === null) return null;
  return groups.find((g) => g.identities.some((i) => i.id === identityId))?.accountId ?? null;
}

/** The identity a composer opens with: the draft's own if it is offered, else its account's first. */
export function initialIdentity(groups: FromGroup[], accountId: number, identityId: number | null): number | null {
  const own = groups.find((g) => g.accountId === accountId);
  if (identityId !== null && own?.identities.some((i) => i.id === identityId)) return identityId;
  return own?.identities[0]?.id ?? null;
}

/** Groups are shown only when there is more than one account to choose from. */
export function showGroups(groups: FromGroup[]): boolean {
  return groups.length > 1;
}

/** An option's text: `Name <address>`, or the address alone. */
export function fromLabel(identity: Pick<Identity, "name" | "email">): string {
  return identity.name && identity.name !== identity.email ? `${identity.name} <${identity.email}>` : identity.email;
}

/** A group's label; an account without a name is shown by an address of its own. */
export function groupLabel(group: FromGroup): string {
  return group.accountName.trim() || group.identities[0]?.email || "Account";
}
