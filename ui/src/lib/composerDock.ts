/**
 * State of the floating composer dock of the web client (card p3-04; see
 * "P4: floating composer in the web client" in docs/02-architecture.md).
 * Pure functions: the dock is a value, every operation returns a new one.
 */

export type PanelMode = "expanded" | "minimised" | "maximised";

export interface Panel {
  draftId: number;
  accountId: number;
  /** The subject as typed, for the title bar. */
  subject: string;
  mode: PanelMode;
  /** Increases on every use; the smallest value among expanded panels is the one minimised first. */
  used: number;
}

export interface Dock {
  /** In the order the panels were opened; the view shows the newest on the left. */
  panels: Panel[];
  clock: number;
}

/** Drafts open at once. */
export const MAX_PANELS = 4;
/** Windows below this width get a single sheet instead of a row of panels. */
export const NARROW_PX = 720;
/** Windows at least this wide may show two expanded panels. */
export const WIDE_PX = 1100;

export const emptyDock: Dock = { panels: [], clock: 0 };

/** How many panels may be expanded (not counting a maximised one) at this window width. */
export function expandedLimit(width: number): number {
  return width >= WIDE_PX ? 2 : 1;
}

export function isNarrow(width: number): boolean {
  return width < NARROW_PX;
}

export function titleFor(subject: string): string {
  const text = subject.trim();
  return text === "" ? "New message" : text;
}

export type OpenResult = { dock: Dock; refused: string | null };

export const TOO_MANY = "Close or send one of the open messages first.";

/** Opens a draft expanded, or brings it forward when it is already open. */
export function open(dock: Dock, draft: { draftId: number; accountId: number; subject: string }, width: number): OpenResult {
  const existing = dock.panels.find((p) => p.draftId === draft.draftId);
  if (existing) return { dock: restore(dock, draft.draftId, width), refused: null };
  if (dock.panels.length >= MAX_PANELS) return { dock, refused: TOO_MANY };
  const clock = dock.clock + 1;
  const panels = [...dock.panels, { ...draft, mode: "expanded" as PanelMode, used: clock }];
  return { dock: fit({ panels, clock }, draft.draftId, width), refused: null };
}

/** Minimises the expanded panels used longest ago until the limit holds; `keep` is never minimised. */
function fit(dock: Dock, keep: number, width: number): Dock {
  const limit = expandedLimit(width);
  let panels = dock.panels;
  for (;;) {
    const expanded = panels.filter((p) => p.mode === "expanded");
    if (expanded.length <= limit) break;
    const victim = expanded.filter((p) => p.draftId !== keep).sort((a, b) => a.used - b.used)[0];
    if (!victim) break;
    panels = panels.map((p) => (p === victim ? { ...p, mode: "minimised" as PanelMode } : p));
  }
  return { ...dock, panels };
}

function update(dock: Dock, draftId: number, change: (p: Panel) => Panel): Dock {
  return { ...dock, panels: dock.panels.map((p) => (p.draftId === draftId ? change(p) : p)) };
}

function touch(dock: Dock, draftId: number, mode: PanelMode): Dock {
  const clock = dock.clock + 1;
  return update({ ...dock, clock }, draftId, (p) => ({ ...p, mode, used: clock }));
}

export function minimise(dock: Dock, draftId: number): Dock {
  return update(dock, draftId, (p) => ({ ...p, mode: "minimised" }));
}

/** Expands a minimised or maximised panel into the dock, minimising another if the limit needs it. */
export function restore(dock: Dock, draftId: number, width: number): Dock {
  if (!dock.panels.some((p) => p.draftId === draftId)) return dock;
  return fit(touch(dock, draftId, "expanded"), draftId, width);
}

/** Maximises a panel; a maximised panel returns to the dock. Not offered on narrow windows. */
export function toggleMaximise(dock: Dock, draftId: number, width: number): Dock {
  const panel = dock.panels.find((p) => p.draftId === draftId);
  if (!panel) return dock;
  if (panel.mode === "maximised") return restore(dock, draftId, width);
  if (isNarrow(width)) return dock;
  // Only one panel is maximised: a previous one goes back to the dock first.
  let next = dock;
  for (const p of dock.panels) if (p.mode === "maximised") next = update(next, p.draftId, (q) => ({ ...q, mode: "expanded" }));
  return fit(touch(next, draftId, "maximised"), draftId, width);
}

/** Removes a panel: after Close, Send or Discard. */
export function close(dock: Dock, draftId: number): Dock {
  return { ...dock, panels: dock.panels.filter((p) => p.draftId !== draftId) };
}

export function setSubject(dock: Dock, draftId: number, subject: string): Dock {
  const panel = dock.panels.find((p) => p.draftId === draftId);
  if (!panel || panel.subject === subject) return dock;
  return update(dock, draftId, (p) => ({ ...p, subject }));
}

/** What Escape does in a panel that nothing inside has handled: return from maximised, else minimise. Never closes. */
export function escape(dock: Dock, draftId: number, width: number): Dock {
  const panel = dock.panels.find((p) => p.draftId === draftId);
  if (!panel) return dock;
  if (panel.mode === "maximised") return restore(dock, draftId, width);
  if (panel.mode === "expanded") return minimise(dock, draftId);
  return dock;
}

/** Applies a new window width: more expanded panels than it allows are minimised; a maximised panel on a narrow window returns to the dock. */
export function resized(dock: Dock, width: number): Dock {
  let next = dock;
  if (isNarrow(width)) {
    for (const p of dock.panels) if (p.mode === "maximised") next = update(next, p.draftId, (q) => ({ ...q, mode: "expanded" }));
  }
  const newest = [...next.panels].sort((a, b) => b.used - a.used)[0];
  return newest ? fit(next, newest.draftId, width) : next;
}

/** The panel that has focus by default: a maximised one, else the expanded one used last. */
export function frontPanel(dock: Dock): Panel | null {
  const max = dock.panels.find((p) => p.mode === "maximised");
  if (max) return max;
  return [...dock.panels].filter((p) => p.mode === "expanded").sort((a, b) => b.used - a.used)[0] ?? null;
}
