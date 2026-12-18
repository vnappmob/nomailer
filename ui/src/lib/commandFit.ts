import type { Command } from "./CommandBar.svelte";
import type { MenuItem } from "./ContextMenu.svelte";

// Which commands of the command bar move into More when the window is too
// narrow (card ux-67, "Command bar" in docs/06-design-system.md). Pure: the
// component measures the buttons and passes the widths in.

/** Measured widths of the bar's parts, in px. Commands are in bar order. */
export interface BarModel {
  /** Width of the bar's content box. */
  available: number;
  gap: number;
  /** A group separator with its margins. */
  sep: number;
  /** The primary command and More: never collapse. */
  primary: number;
  more: number;
  /** More is always shown (Mail, Calendar); otherwise only while something is hidden. */
  moreAlways: boolean;
  /** Sync, right after the primary command. */
  sync?: { id: string; width: number };
  groups: { id: string; width: number }[][];
  /** `keep`: never leaves the bar (My Day, card ux-118). */
  trailing: { id: string; width: number; keep?: boolean }[];
}

/**
 * The order in which commands leave the bar: from the right end, one at a
 * time, in bar order read backwards, with Sync last. `ids` are in bar order
 * (Sync first, then the groups, then the trailing commands).
 */
export function collapseOrder(ids: string[], syncId?: string): string[] {
  const rest = ids.filter((id) => id !== syncId).reverse();
  return syncId !== undefined && ids.includes(syncId) ? [...rest, syncId] : rest;
}

/** Width of the bar when the commands in `hidden` are gone; More counts when it is always shown or something is hidden. */
export function visibleWidth(m: BarModel, hidden: ReadonlySet<string>): number {
  let items = 1; // the primary command
  let total = m.primary;
  const add = (w: number) => {
    total += w;
    items++;
  };
  if (m.sync && !hidden.has(m.sync.id)) add(m.sync.width);
  for (const group of m.groups) {
    const shown = group.filter((c) => !hidden.has(c.id));
    if (shown.length === 0) continue;
    // A separator goes with its group: none for a group that is gone entirely.
    add(m.sep);
    for (const c of shown) add(c.width);
  }
  for (const c of m.trailing) if (!hidden.has(c.id)) add(c.width);
  if (m.moreAlways || hidden.size > 0) add(m.more);
  return total + m.gap * (items - 1);
}

/** The ids to hide, in the order they leave, until the bar fits; More is counted once something is hidden. */
export function hiddenFor(m: BarModel): Set<string> {
  const ids = [...(m.sync ? [m.sync.id] : []), ...m.groups.flat().map((c) => c.id), ...m.trailing.filter((c) => !c.keep).map((c) => c.id)];
  const hidden = new Set<string>();
  if (visibleWidth(m, hidden) <= m.available + 0.5) return hidden;
  for (const id of collapseOrder(ids, m.sync?.id)) {
    hidden.add(id);
    if (visibleWidth(m, hidden) <= m.available + 0.5) break;
  }
  return hidden;
}

/**
 * The commands hidden from the bar as menu items, in bar order, for the top
 * of More's menu: the same icon, shortcut, label (Unread or Read, Pin or
 * Unpin) and on or off state as on the bar. `anchor` is the More button, which
 * a command that opens a menu under itself (Move to, Snooze) opens it under.
 */
export function overflowItems(hidden: Command[], anchor: HTMLElement, close: () => void): MenuItem[] {
  return hidden.map((c) => ({
    label: c.label,
    icon: c.icon,
    hint: c.hint,
    disabled: c.disabled,
    danger: c.danger,
    checked: c.pressed !== undefined && !c.busy ? c.pressed : undefined,
    onselect: () => {
      close();
      c.run(anchor);
    },
  }));
}

/** More's menu: the hidden commands, a separator, then More's own items. */
export function withOverflow(hidden: MenuItem[], own: MenuItem[]): MenuItem[] {
  if (hidden.length === 0) return own;
  return [...hidden, ...own.map((item, i) => (i === 0 ? { ...item, separator: true } : item))];
}

/** The parts of a command that can change the width of its button. */
export interface ShapedCommand {
  id: string;
  label: string;
  icon?: string;
  disabled?: boolean;
  pressed?: boolean;
  busy?: boolean;
  danger?: boolean;
  keep?: boolean;
  overflowOnly?: boolean;
  menu?: unknown;
}

/**
 * A key that changes exactly when a command bar must be measured again (card perf-09): the
 * commands, their labels and states. The bar is rebuilt as new objects whenever the page
 * re-evaluates it, so comparing the objects themselves would measure it for nothing.
 */
export function commandShape(commands: readonly (ShapedCommand | undefined)[]): string {
  return commands
    .map((c) =>
      c ? [c.id, c.label, c.icon ?? "", c.disabled ? 1 : 0, c.pressed ? 1 : 0, c.busy ? 1 : 0, c.danger ? 1 : 0, c.keep ? 1 : 0, c.overflowOnly ? 1 : 0, c.menu ? 1 : 0].join("\u0001") : "-",
    )
    .join("\u0002");
}
