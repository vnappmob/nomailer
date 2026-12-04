/**
 * The title of an account's header in the folder, calendar and contact panes
 * (card ux-79, mockups `mail-acct-quota` and `mail-acct-head-spec`): the
 * account's name, or its address when the name is the address (or empty), so
 * one line never says the same thing twice. The address of a titled account
 * is the tooltip.
 */
export interface AccountHeadTitle {
  /** What the header shows. */
  title: string;
  /** The address to show on hover and focus; null when the title already is the address. */
  tip: string | null;
}

export function accountHeadTitle(name: string, address: string): AccountHeadTitle {
  const n = name.trim();
  if (n === "" || n.toLowerCase() === address.trim().toLowerCase()) return { title: address, tip: null };
  return { title: n, tip: address };
}

/** The accessible name of a header: "Work, minh.tran@example.test", or the address alone. */
export function accountHeadLabel(name: string, address: string): string {
  const { title, tip } = accountHeadTitle(name, address);
  return tip === null ? title : `${title}, ${tip}`;
}
