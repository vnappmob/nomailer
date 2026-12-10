<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import type { Occurrence } from "../bridge";
  import { IS_MAC } from "../lib/shortcuts";
  import { addDays, isAllDayLike, onDay, rowWeek, sameDay } from "./dates";
  import { DAY_SECONDS, cellAt, daysText, passedThreshold, shiftMs, shiftText, spanLabel, spanRange } from "./direct";
  import { COMMIT_AFTER_MS, NO_EDIT, applyStep, dayBounds, editSeconds, eventKeyStep, isNoEdit, isPlainArrow, nextInOrder, type KeyEdit } from "./directKeys";
  import DragTip from "./DragTip.svelte";
  import KeyHint from "./KeyHint.svelte";
  import QuickStrip from "./QuickStrip.svelte";
  import { DAY_EVENT_START, emptyMenu, isMenuKey, moveCell, startsEvent } from "./emptyTime";
  import ContextMenu, { type MenuItem } from "../lib/ContextMenu.svelte";

  /**
   * The month view: whole weeks, each day listing its events (all-day ones
   * first). The day number opens the day; a double-click on a day creates an
   * event on it. Dragging an event to another day moves it, keeping its time
   * of day and, for an all-day or multi-day event, its length; Option (Ctrl
   * outside macOS) copies it; dragging on empty space across days makes an
   * all-day event with its title typed in place (card ux-114, slice 2). A
   * click on empty space selects the day, typing or Enter starts an event at
   * 09:00 on it, and a right-click opens the menu of empty time (card ux-117).
   */
  let {
    days,
    month,
    occurrences,
    now,
    selectedKey,
    keyOf,
    styleOf,
    weekNumbers = false,
    canMove,
    canCopy = false,
    readOnlyName,
    quickCalendars = [],
    quickCalendarId = null,
    onselect,
    onopen,
    onmenu,
    onday,
    oncreate,
    onmove,
    oncopy,
    onquickcreate,
    onmorecreate,
    onnewmeeting,
  }: {
    days: Date[];
    month: number;
    occurrences: Occurrence[];
    now: number;
    selectedKey: string | null;
    keyOf: (o: Occurrence) => string;
    /** The custom properties (`--c`, `--c-soft`, `--c-text`) of the event's calendar. */
    styleOf: (o: Occurrence) => string;
    /** A column with the ISO week number of each row. */
    weekNumbers?: boolean;
    canMove?: (o: Occurrence) => boolean;
    /** Some calendar takes a copy: Option-drag copies out of a read-only calendar. */
    canCopy?: boolean;
    /** The name of the event's calendar, for "Can't move: … is read-only". */
    readOnlyName?: (o: Occurrence) => string;
    /** The calendars a new event may go to; none: dragging on empty space does nothing. */
    quickCalendars?: { id: number; name: string; group: string | null }[];
    /** The calendar a new event goes to first (card ux-89). */
    quickCalendarId?: number | null;
    onselect: (o: Occurrence, anchor: HTMLElement) => void;
    onopen: (o: Occurrence) => void;
    /** Opens the event's context menu at a point (card ux-112). */
    onmenu?: (o: Occurrence, x: number, y: number) => void;
    onday: (day: Date) => void;
    oncreate: (day: Date) => void;
    /** The event moved `deltaSeconds` (whole days, on its own clock). */
    onmove?: (o: Occurrence, deltaSeconds: number) => void;
    /** A copy of the event, `deltaSeconds` later (negative: earlier). */
    oncopy?: (o: Occurrence, deltaSeconds: number) => void;
    /** Enter in the title field of a bar made by dragging: an all-day event from `start` to `end` (midnight after the last day). */
    onquickcreate?: (start: Date, end: Date, title: string, calendarId: number, allDay: boolean) => void;
    /** More options in the strip: the editor, with the times, the title and the calendar chosen. */
    onmorecreate?: (start: Date, end: Date, title: string, calendarId: number, allDay: boolean) => void;
    /** New meeting in the menu of empty time: the editor with these times, the attendees field focused (card ux-117). */
    onnewmeeting?: (start: Date, end: Date, allDay: boolean) => void;
  } = $props();

  function menuAt(e: MouseEvent | KeyboardEvent, o: Occurrence) {
    if (!onmenu) return;
    e.preventDefault();
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    if (e instanceof MouseEvent && e.type === "contextmenu") onmenu(o, e.clientX, e.clientY);
    else onmenu(o, box.left, box.bottom);
  }

  const MAX = 3;
  const COLUMNS = 7;
  const head = $derived(days.slice(0, 7).map((d) => d.toLocaleDateString(undefined, { weekday: "short" })));
  const rows = $derived(Math.max(1, days.length / COLUMNS));
  const offset = $derived(weekNumbers ? 1 : 0);
  const perDay = $derived(
    days.map((d) =>
      occurrences
        .filter((o) => onDay(o, d))
        .sort((a, b) => Number(isAllDayLike(b)) - Number(isAllDayLike(a)) || a.start - b.start),
    ),
  );

  function time(t: number): string {
    return new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  // ---- direct manipulation (card ux-114, slice 2) -----------------------------------
  //
  // One gesture at a time, tracked from the window's pointer events so it
  // survives leaving the cell it began in. The unit is a day: the cell under
  // the pointer, as an index into `days`. Nothing is written until the pointer
  // is released inside the grid.

  type Kind = "move" | "create";
  interface Gesture {
    kind: Kind;
    o: Occurrence | null;
    key: string;
    /** The element a click selects from. */
    el: HTMLElement | null;
    /** The cell the press was in. */
    idx: number;
    /** The cells the event covers in this view. */
    first: number;
    last: number;
    x0: number;
    y0: number;
    x: number;
    y: number;
    moved: boolean;
    copy: boolean;
    /** The pointer is outside the grid: release cancels. */
    outside: boolean;
  }

  let g = $state<Gesture | null>(null);
  /** The change a run of key presses has added up to, not yet saved (slice 3). */
  let kb = $state<{ key: string; o: Occurrence; first: number; last: number; edit: KeyEdit } | null>(null);
  let monthEl = $state<HTMLDivElement | null>(null);
  let cellEls = $state<(HTMLElement | undefined)[]>([]);
  let quickInput = $state<HTMLInputElement | null>(null);
  /**
   * The bar made by dragging across days, with its title field, until Enter, Esc or a click elsewhere;
   * `timed`: an event at 09:00 started on a selected cell (card ux-117), whose selection Escape gives back.
   */
  let quick = $state<{ first: number; last: number; title: string; calendarId: number; timed: boolean; from: number | null } | null>(null);
  /** The selected day cell (card ux-117). */
  let sel = $state<number | null>(null);
  /** The menu of empty time, at a point, for the selected cell. */
  let cellMenu = $state<{ x: number; y: number } | null>(null);

  const canCreate = $derived(quickCalendars.length > 0);
  const copyKey = (e: { altKey: boolean; ctrlKey: boolean }) => (IS_MAC ? e.altKey : e.ctrlKey);
  const copyName = IS_MAC ? "Option" : "Ctrl";

  /** The cell under a client point, kept inside the grid. */
  function cellIndex(x: number, y: number): number {
    const a = cellEls[0]?.getBoundingClientRect();
    const b = cellEls[COLUMNS - 1]?.getBoundingClientRect();
    if (!a || !b) return 0;
    return cellAt(x, y, { left: a.left, top: a.top, width: b.right - a.left, cellHeight: a.height }, COLUMNS, rows);
  }

  /** The cells an occurrence covers in this view. */
  function cellsOf(o: Occurrence): { first: number; last: number } {
    let first = -1;
    let last = -1;
    days.forEach((d, i) => {
      if (onDay(o, d)) {
        if (first < 0) first = i;
        last = i;
      }
    });
    return { first: Math.max(first, 0), last: Math.max(last, 0) };
  }

  const live = $derived.by(() => {
    if (!g && kb) {
      // Keys: the cells the pending change puts the event on.
      const shift = kb.edit.days;
      return { kind: "move" as const, first: kb.first + shift, last: kb.last + shift, shift, copying: false, denied: false };
    }
    if (!g || !g.moved) return null;
    const here = cellIndex(g.x, g.y);
    if (g.kind === "create") return { kind: "create" as const, ...spanRange(g.idx, here), shift: 0, copying: false, denied: false };
    const shift = here - g.idx;
    const copying = g.copy && canCopy && g.o !== null;
    const denied = g.o !== null && !(canMove?.(g.o) ?? true) && !copying;
    return { kind: "move" as const, first: g.first + shift, last: g.last + shift, shift, copying, denied };
  });

  const clampCell = (i: number) => Math.min(Math.max(i, 0), days.length - 1);
  const dayAtCell = (i: number) => days[clampCell(i)] ?? days[0] ?? new Date();

  const tipText = $derived.by((): { a: string; b?: string } | null => {
    const l = live;
    if (!l || !g) return null;
    if (g.outside) return { a: "Release to cancel" };
    if (l.denied && g.o) {
      return { a: `Can't move: ${readOnlyName?.(g.o) ?? "this calendar"} is read-only.`, b: canCopy ? `${copyName}-drag makes a copy in your calendar.` : undefined };
    }
    const n = l.last - l.first + 1;
    if (l.kind === "create") return n > 1 ? { a: spanLabel(dayAtCell(l.first), dayAtCell(l.last)), b: `${daysText(n)} · all day` } : null;
    if (l.shift === 0 || !g.o) return null;
    const whole = isAllDayLike(g.o);
    const where = whole
      ? spanLabel(dayAtCell(l.first), dayAtCell(l.last))
      : `${dayAtCell(l.first).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" })} · ${time(g.o.start)} – ${time(g.o.end)}`;
    const how = `${whole ? "Same length" : "Same time"}, ${shiftText(l.shift, 0)}`;
    return l.copying ? { a: `Copy · ${where}`, b: how } : { a: where, b: how };
  });

  const tipAt = $derived.by(() => {
    if (!tipText || !g || !monthEl) return null;
    const box = monthEl.getBoundingClientRect();
    const x = g.x - box.left;
    const flip = x > box.width - 240;
    return { left: flip ? x - 14 : x + 14, top: Math.max(0, g.y - box.top + 14), flip };
  });

  /** The bar being made, one piece for each week it covers. */
  const bar = $derived.by(() => {
    const r = quick ?? (live?.kind === "create" && !g?.outside && live.last > live.first ? live : null);
    if (!r) return [];
    const out: { row: number; c0: number; n: number; head: boolean }[] = [];
    for (let w = Math.floor(r.first / COLUMNS); w <= Math.floor(r.last / COLUMNS); w++) {
      const c0 = w === Math.floor(r.first / COLUMNS) ? r.first % COLUMNS : 0;
      const c1 = w === Math.floor(r.last / COLUMNS) ? r.last % COLUMNS : COLUMNS - 1;
      out.push({ row: w, c0, n: c1 - c0 + 1, head: w === Math.floor(r.first / COLUMNS) });
    }
    return out;
  });

  const moving = $derived(live && live.kind === "move" && !live.denied && !g?.outside && live.shift !== 0 ? live : null);
  /** The event the landing copy shows: the one dragged, or the one moved with the keys. */
  const movingEvent = $derived(g?.o ?? kb?.o ?? null);
  const movingKey = $derived(g ? g.key : (kb?.key ?? ""));

  function inCells(i: number): "drop" | "pick" | "" {
    if (!live || g?.outside || live.denied) return "";
    if (live.kind === "create") return live.last > live.first && i >= live.first && i <= live.last ? "pick" : "";
    return live.shift !== 0 && i >= live.first && i <= live.last ? "drop" : "";
  }

  function begin(kind: Kind, e: PointerEvent, o: Occurrence | null, idx: number, el: HTMLElement | null) {
    if (e.button !== 0) return;
    quick = null;
    commitKb(false);
    sel = null;
    const span = o ? cellsOf(o) : { first: idx, last: idx };
    g = { kind, o, key: o ? keyOf(o) : "", el, idx, ...span, x0: e.clientX, y0: e.clientY, x: e.clientX, y: e.clientY, moved: false, copy: copyKey(e), outside: false };
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      // A pointer the browser no longer tracks; the window's listeners still end the gesture.
    }
    window.addEventListener("pointermove", track);
    window.addEventListener("pointerup", finish);
    window.addEventListener("pointercancel", end);
    window.addEventListener("keydown", gestureKey, true);
    window.addEventListener("keyup", gestureKey, true);
  }

  function end() {
    g = null;
    window.removeEventListener("pointermove", track);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", end);
    window.removeEventListener("keydown", gestureKey, true);
    window.removeEventListener("keyup", gestureKey, true);
  }

  function inside(x: number, y: number): boolean {
    const r = monthEl?.getBoundingClientRect();
    return !r || (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom);
  }

  function track(e: PointerEvent) {
    if (!g) return;
    const moved = g.moved || passedThreshold(e.clientX - g.x0, e.clientY - g.y0);
    g = { ...g, x: e.clientX, y: e.clientY, moved, copy: copyKey(e), outside: moved && !inside(e.clientX, e.clientY) };
  }

  function gestureKey(e: KeyboardEvent) {
    if (!g) return;
    if (e.key === "Escape" && e.type === "keydown") {
      e.stopPropagation();
      end();
    } else if (e.key === (IS_MAC ? "Alt" : "Control")) {
      g = { ...g, copy: e.type === "keydown" };
    }
  }

  function finish() {
    const cur = g;
    const l = live;
    end();
    if (!cur) return;
    if (!cur.moved) {
      if (cur.o && cur.el) onselect(cur.o, cur.el);
      else if (cur.kind === "create") selectCell(cur.idx);
      return;
    }
    if (cur.outside || !l || l.denied) return;
    // A drag inside one cell makes nothing; the double-click makes an event.
    if (cur.kind === "create") {
      if (l.last > l.first) void openQuick(l.first, l.last);
      return;
    }
    if (l.shift === 0 || !cur.o) return;
    if (l.copying) oncopy?.(cur.o, l.shift * DAY_SECONDS);
    else onmove?.(cur.o, l.shift * DAY_SECONDS);
  }

  function down(e: PointerEvent, o: Occurrence, i: number) {
    begin("move", e, o, i, e.currentTarget as HTMLElement);
  }

  function pressCell(e: PointerEvent, i: number) {
    if (e.target !== e.currentTarget) return;
    // Without a calendar to write to, a click still selects (for the keys) but nothing is dragged.
    if (!canCreate) {
      if (e.button === 0) selectCell(i);
      return;
    }
    begin("create", e, null, i, null);
  }

  async function openQuick(first: number, last: number, timed = false, text = "") {
    const from = timed ? sel : null;
    sel = null;
    quick = { first, last, title: text, calendarId: quickCalendarId ?? quickCalendars[0]?.id ?? 0, timed, from };
    await tick();
    quickInput?.focus();
    if (text) quickInput?.setSelectionRange(text.length, text.length);
  }

  function quickDates(q: NonNullable<typeof quick>): [Date, Date] {
    if (q.timed) {
      const s = new Date(dayAtCell(q.first));
      s.setHours(0, DAY_EVENT_START, 0, 0);
      return [s, new Date(s.getTime() + 30 * 60_000)];
    }
    return [new Date(dayAtCell(q.first)), addDays(dayAtCell(q.last), 1)];
  }

  // ---- selecting a day cell (card ux-117) ---------------------------------------------
  //
  // A click on empty space selects the cell; the arrow keys go on from there.
  // A click never writes: typing, Enter, a double-click or a menu command starts
  // an event. Shift+click moves the selection too (no range; dragging across
  // days makes an all-day event).

  const longDay = (i: number) => dayAtCell(i).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });

  function selectCell(i: number) {
    sel = clampCell(i);
    announced = `${longDay(sel)}, empty${canCreate ? ". Type to add an event, or press Enter." : ""}`;
    if (document.activeElement !== monthEl) monthEl?.focus({ preventScroll: true });
  }

  function cellMenuAt(e: MouseEvent, i: number) {
    if (e.target !== e.currentTarget) return;
    e.preventDefault();
    quick = null;
    selectCell(i);
    cellMenu = { x: e.clientX, y: e.clientY };
  }

  const MENU_ICON = { event: "calendarAdd", allday: "calendarAllDay", meeting: "meeting" } as const;

  const cellMenuItems = $derived.by((): MenuItem[] => {
    if (!cellMenu || sel === null) return [];
    const model = emptyMenu("month", { day: dayAtCell(sel), writable: canCreate });
    return [
      { label: model.heading, heading: true, onselect: () => {} },
      ...model.rows.map((r) => ({
        label: r.label,
        icon: MENU_ICON[r.command],
        note: r.note,
        hint: r.primary ? "↩" : undefined,
        disabled: model.disabled,
        onselect: () => runMenu(r.command),
      })),
    ];
  });

  function runMenu(command: "event" | "allday" | "meeting") {
    const i = sel;
    cellMenu = null;
    if (i === null) return;
    if (command === "event") void openQuick(i, i, true);
    else if (command === "allday") {
      sel = null;
      void openQuick(i, i);
    } else {
      sel = null;
      const s = new Date(dayAtCell(i));
      s.setHours(0, DAY_EVENT_START, 0, 0);
      onnewmeeting?.(s, new Date(s.getTime() + 30 * 60_000), false);
    }
  }

  function closeCellMenu() {
    cellMenu = null;
    // Closed with Escape or Tab: the keys go on in the grid at once, so a character typed next is not lost.
    if (document.activeElement?.closest('[role="menu"]')) monthEl?.focus({ preventScroll: true });
    // A menu closed by a press elsewhere leaves the selection only if the month kept the focus
    // (after the menu has given the focus back where it came from).
    setTimeout(() =>
      setTimeout(() => {
        if (!quick && !cellMenu && document.activeElement !== monthEl) sel = null;
      }),
    );
  }

  /** Keys on the month itself, with a cell selected: arrows, Enter or a character, the menu keys, Escape. */
  function monthKey(e: KeyboardEvent) {
    if (e.target !== monthEl || sel === null || quick) return;
    if (e.key === "Escape") {
      sel = null;
      return;
    }
    if (isMenuKey(e)) {
      e.preventDefault();
      e.stopPropagation();
      const box = cellEls[sel]?.getBoundingClientRect();
      if (box) cellMenu = { x: box.left, y: box.bottom };
      return;
    }
    const next = e.altKey || e.ctrlKey || e.metaKey || e.shiftKey ? null : moveCell(sel, e.key, days.length, COLUMNS);
    if (next !== null) {
      e.preventDefault();
      e.stopPropagation();
      selectCell(next);
    } else if (canCreate && startsEvent(e)) {
      e.preventDefault();
      e.stopPropagation();
      void openQuick(sel, sel, true, e.key === "Enter" ? "" : e.key);
    }
  }

  function saveQuick() {
    const q = quick;
    if (!q || q.title.trim() === "") return;
    quick = null;
    if (q.from !== null) void tick().then(() => monthEl?.focus({ preventScroll: true }));
    const [s, e] = quickDates(q);
    onquickcreate?.(s, e, q.title.trim(), q.calendarId, !q.timed);
  }

  function moreOptions() {
    const q = quick;
    if (!q) return;
    quick = null;
    const [s, e] = quickDates(q);
    onmorecreate?.(s, e, q.title.trim(), q.calendarId, !q.timed);
  }

  function quickKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      const from = quick?.from ?? null;
      quick = null;
      if (from !== null) {
        // Back to the cell the event was started from.
        sel = from;
        void tick().then(() => monthEl?.focus({ preventScroll: true }));
      }
    } else if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
      e.preventDefault();
      saveQuick();
    }
  }

  /** A press outside the bar and its strip: a typed title is saved (as Apple Calendar does), an empty one is dropped. */
  function pressElsewhere(e: PointerEvent) {
    if (!quick || (e.target instanceof Element && e.target.closest("[data-quick]"))) return;
    if (quick.title.trim() !== "") saveQuick();
    else quick = null;
  }

  $effect(() => {
    if (!quick) return;
    window.addEventListener("pointerdown", pressElsewhere, true);
    return () => window.removeEventListener("pointerdown", pressElsewhere, true);
  });

  // The period changed: a bar that was waiting for its title belongs to the old one.
  $effect(() => {
    void days;
    quick = null;
    sel = null;
    cellMenu = null;
  });

  onDestroy(() => {
    end();
    commitKb(false);
  });

  // ---- keys (card ux-114, slice 3) -------------------------------------------------
  //
  // Option+Up and Down move the focused event a week, Cmd+Option+Left and Right
  // a day (Ctrl+Alt elsewhere; Option+Left and Right already change the
  // period). A run of key presses is one pending change, shown on the cells at
  // once and saved once, after COMMIT_AFTER_MS without a key or when the focus
  // leaves the event: one queued change and one Undo. Escape puts the event
  // back. The arrow keys move the focus between events in reading order.

  let kbTimer = 0;
  let announced = $state("");
  let refocus: string | null = null;
  let refocusTimer = 0;

  const title = (o: Occurrence) => o.title || "(No title)";

  function kbText(o: Occurrence, edit: KeyEdit): string {
    const { startBy } = editSeconds(edit, "month");
    const t = shiftMs(o.start, startBy);
    const day = new Date(t).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
    return `${title(o)}, ${day}${isAllDayLike(o) ? "" : ` ${time(t)}`}`;
  }

  function keyStep(e: KeyboardEvent, o: Occurrence): boolean {
    const step = eventKeyStep(e, IS_MAC, "month");
    if (!step) return false;
    e.preventDefault();
    e.stopPropagation();
    const key = keyOf(o);
    if (!(canMove?.(o) ?? true)) {
      announced = `Can't move: ${readOnlyName?.(o) ?? "this calendar"} is read-only.`;
      return true;
    }
    if (kb && kb.key !== key) commitKb(false);
    const cur = kb ?? { key, o, ...cellsOf(o), edit: NO_EDIT };
    const edit = applyStep(cur.edit, step, dayBounds(cur.last - cur.first + 1));
    window.clearTimeout(kbTimer);
    if (isNoEdit(edit)) {
      kb = null;
      announced = `${title(o)}, back where it was`;
      return true;
    }
    kb = { ...cur, edit };
    kbTimer = window.setTimeout(() => commitKb(true), COMMIT_AFTER_MS);
    announced = kbText(o, edit);
    return true;
  }

  /** Saves the pending change as one move. */
  function commitKb(restoreFocus: boolean) {
    window.clearTimeout(kbTimer);
    const k = kb;
    kb = null;
    if (!k || isNoEdit(k.edit)) return;
    if (restoreFocus) {
      refocus = k.key;
      window.clearTimeout(refocusTimer);
      refocusTimer = window.setTimeout(() => (refocus = null), 8000);
    }
    onmove?.(k.o, editSeconds(k.edit, "month").startBy);
  }

  function focusKey(key: string) {
    monthEl?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus();
  }

  function eventKey(e: KeyboardEvent, o: Occurrence) {
    if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      menuAt(e, o);
    } else if (e.key === "Escape" && kb?.key === keyOf(o)) {
      e.preventDefault();
      e.stopPropagation();
      window.clearTimeout(kbTimer);
      kb = null;
      announced = `${title(o)}, put back`;
    } else if (!keyStep(e, o) && isPlainArrow(e)) {
      e.preventDefault();
      const order = perDay.flatMap((list) => list.slice(0, MAX).map(keyOf));
      const to = nextInOrder(order, keyOf(o), e.key);
      if (to) focusKey(to);
    }
  }

  /** After the change was saved the event is drawn in another cell: the focus follows it. */
  $effect(() => {
    void occurrences;
    const key = refocus;
    if (!key) return;
    void tick().then(() => {
      const now = document.activeElement;
      if (refocus !== key || (now && now !== document.body && !monthEl?.contains(now))) return;
      const el = monthEl?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`);
      if (el) {
        refocus = null;
        el.focus();
      }
    });
  });

  // The period changed under a pending change: save it for the event it belongs to.
  $effect(() => {
    void days;
    untrack(() => commitKb(false));
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="month"
  class:numbered={weekNumbers}
  class:g-move={g?.moved && live?.kind === "move" && !live.denied && !live.copying && !g.outside}
  class:g-copy={g?.moved && live?.copying && !g.outside}
  class:g-denied={g?.moved && (live?.denied || g.outside)}
  bind:this={monthEl}
  style:--weeks={rows}
  tabindex="-1"
  role="application"
  aria-label="Month. Click a day, then type to add an event."
  onkeydown={monthKey}
  onblur={() => !cellMenu && (sel = null)}
>
  {#if weekNumbers}<span class="dow wk" title="Week number" style:grid-row="1" style:grid-column="1">Wk</span>{/if}
  {#each head as h, c (h)}<span class="dow" style:grid-row="1" style:grid-column={c + 1 + offset}>{h}</span>{/each}
  {#each days as day, i (day.getTime())}
    {@const list = perDay[i] ?? []}
    {@const mark = inCells(i)}
    {#if weekNumbers && i % 7 === 0}
      {@const w = rowWeek(days.slice(i, i + 7))}
      <span class="weekno" title="Week {w.week}, {w.year}" style:grid-row={i / 7 + 2} style:grid-column="1">{w.week}</span>
    {/if}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="cell"
      class:other={day.getMonth() !== month}
      class:weekend={day.getDay() === 0 || day.getDay() === 6}
      class:drop={mark === "drop"}
      class:pick={mark === "pick"}
      class:creatable={canCreate}
      class:sel={sel === i && !quick}
      bind:this={cellEls[i]}
      style:grid-row={Math.floor(i / 7) + 2}
      style:grid-column={(i % 7) + 1 + offset}
      onpointerdown={(e) => pressCell(e, i)}
      oncontextmenu={(e) => cellMenuAt(e, i)}
      ondblclick={(e) => e.target === e.currentTarget && oncreate(day)}
    >
      <button class="num" class:today={sameDay(day, new Date(now))} onclick={() => onday(day)} aria-label="Open {day.toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long' })}"
        >{day.getDate()}</button
      >
      {#each list.slice(0, MAX) as o (keyOf(o))}
        {@const whole = isAllDayLike(o)}
        {@const writable = canMove?.(o) ?? true}
        <button
          class="event"
          class:whole
          class:writable
          class:ghosted={!!moving && !moving.copying && movingKey === keyOf(o)}
          class:selected={selectedKey === keyOf(o)}
          class:tentative={o.myStatus === "tentative" || o.showAs === "tentative"}
          class:free={o.showAs === "free"}
          style={styleOf(o)}
          title={o.title}
          data-key={keyOf(o)}
          onpointerdown={(e) => down(e, o, i)}
          onclick={(e) => e.detail === 0 && onselect(o, e.currentTarget)}
          oncontextmenu={(e) => menuAt(e, o)}
          onkeydown={(e) => eventKey(e, o)}
          onfocusout={() => kb?.key === keyOf(o) && commitKb(false)}
          ondblclick={() => onopen(o)}
          >{#if !whole}<span class="time">{time(o.start)}</span>{/if}<span class="title">{#if o.private}<span class="lock" aria-label="Private" title="Private">🔒︎</span>{/if}{o.title || "(No title)"}</span></button
        >
      {/each}
      {#if list.length > MAX}
        <button class="more link" onclick={() => onday(day)}>{list.length - MAX} more</button>
      {/if}
      {#if sel === i && !quick && canCreate && list.length < MAX}
        <span class="mhint" aria-hidden="true">Type to add an event</span>
      {/if}
      {#if moving && movingEvent && i >= moving.first && i <= moving.last}
        {@const o = movingEvent}
        {@const whole = isAllDayLike(o)}
        <span class="event landing" class:whole style={styleOf(o)} aria-hidden="true"
          >{#if !whole}<span class="time">{time(o.start)}</span>{/if}<span class="title">{o.title || "(No title)"}</span></span
        >
      {/if}
    </div>
  {/each}
  {#each bar as seg (seg.row)}
    <div class="nbar" class:head={seg.head} data-new-block style:grid-row={seg.row + 2} style:grid-column="{seg.c0 + 1 + offset} / span {seg.n}" class:quick={!!quick} data-quick={quick ? "" : undefined}>
      {#if seg.head}
        {#if quick}
          <input class="in" bind:this={quickInput} bind:value={quick.title} placeholder={quick.timed ? `New event · ${time(quickDates(quick)[0].getTime())}` : "New all-day event"} aria-label="Event title" onkeydown={quickKey} />
        {:else}
          <span class="in ph">New all-day event</span>
        {/if}
      {/if}
    </div>
  {/each}
  {#if quick}
    {@const row = Math.floor(quick.first / COLUMNS)}
    {@const col = Math.min(quick.first % COLUMNS, COLUMNS - 3)}
    <QuickStrip
      calendars={quickCalendars}
      bind:calendarId={quick.calendarId}
      style="grid-row:{row + 2};grid-column:{col + 1 + offset};left:4px;{row >= rows - 2 ? 'bottom:calc(100% - 26px)' : 'top:54px'}"
      onmore={moreOptions}
      onkeydown={quickKey}
    />
  {/if}
  {#if tipText && tipAt}
    <DragTip a={tipText.a} b={tipText.b} left={tipAt.left} top={tipAt.top} flip={tipAt.flip} />
  {/if}
  {#if cellMenu && cellMenuItems.length > 0}
    <ContextMenu x={cellMenu.x} y={cellMenu.y} label="New event" items={cellMenuItems} onclose={closeCellMenu} />
  {/if}
  {#if kb}<KeyHint title={kb.o.title} mode="month" />{/if}
  <div class="sr-only" role="status" aria-live="polite" data-key-status>{announced}</div>
</div>

<style>
  .month {
    position: relative;
    user-select: none;
    -webkit-user-select: none;
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    grid-template-rows: auto repeat(var(--weeks), minmax(0, 1fr));
    height: 100%;
    min-height: 0;
    background: var(--surface);
  }
  .month:focus {
    outline: none;
  }
  .month.numbered {
    grid-template-columns: 36px repeat(7, minmax(0, 1fr));
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
    border: 0;
  }
  .dow.wk,
  .weekno {
    padding-inline: var(--space-2);
    text-align: center;
    color: var(--text-tertiary);
  }
  .weekno {
    padding-top: var(--space-3);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    border-right: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
    background: var(--pane-folders);
  }
  .dow {
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-sm);
    color: var(--text-secondary);
    border-bottom: 1px solid var(--line);
  }
  .cell {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
    overflow: hidden;
    padding: var(--space-2);
    border-right: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
  }
  .cell.weekend {
    background: var(--off-hours);
  }
  .num {
    align-self: flex-start;
    min-width: 24px;
    height: 22px;
    padding: 0 var(--space-2);
    border: 0;
    background: transparent;
    box-shadow: none;
    border-radius: var(--radius-full);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--text);
  }
  .other .num {
    color: var(--text-tertiary);
  }
  .num.today {
    background: var(--accent);
    color: var(--accent-text);
  }
  .event {
    display: flex;
    flex: none;
    justify-content: flex-start;
    gap: var(--space-2);
    align-items: baseline;
    min-width: 0;
    height: 20px;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: none;
    color: var(--text);
    font-size: var(--text-xs);
    text-align: left;
  }
  .event::before {
    content: "";
    flex: none;
    align-self: center;
    width: 6px;
    height: 6px;
    border-radius: var(--radius-full);
    background: var(--c);
  }
  .event.whole {
    background: var(--c-soft);
    color: var(--c-text);
    border-left: 3px solid var(--c);
  }
  .event.whole::before {
    display: none;
  }
  .event.free {
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--c);
  }
  .lock {
    font-size: 10px;
    margin-right: 3px;
  }
  .event.tentative {
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 6px,
      color-mix(in srgb, var(--c) 22%, transparent) 6px 8px
    );
  }
  .event.selected {
    outline: 2px solid var(--c);
  }
  .event {
    touch-action: none;
  }
  .event.writable {
    cursor: move;
  }
  /* Where the event was, while it is dragged away: dashed, in the calendar's colour. */
  .event.ghosted {
    box-shadow: inset 0 0 0 1.5px var(--c);
    background: color-mix(in srgb, var(--c) 7%, transparent);
    color: var(--text-secondary);
    border-left-color: transparent;
    opacity: 0.8;
  }
  .event.ghosted::before {
    display: none;
  }
  /* The event in the cell it would land in: lifted, in its calendar's colour. */
  .event.landing {
    background: var(--c-soft);
    color: var(--c-text);
    box-shadow: 0 0 0 2px var(--c), var(--shadow-2);
    pointer-events: none;
  }
  .event.landing::before {
    display: none;
  }
  .cell.drop {
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .cell.pick {
    background: var(--accent-soft);
  }
  /* The selected day (card ux-117): the slot cursor's look, inside the cell. */
  .cell.sel {
    box-shadow: inset 0 0 0 2px var(--focus);
    background: color-mix(in srgb, var(--focus) 12%, var(--surface));
  }
  .mhint {
    padding: 0 var(--space-2);
    font-size: var(--text-xs);
    line-height: 20px;
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none;
  }
  .g-move,
  .g-move :global(*) {
    cursor: move !important;
  }
  .g-copy,
  .g-copy :global(*) {
    cursor: copy !important;
  }
  .g-denied,
  .g-denied :global(*) {
    cursor: not-allowed !important;
  }
  /* The all-day bar made by dragging across days, one piece for each week, then holding the title field. */
  .nbar {
    align-self: start;
    z-index: 4;
    height: 20px;
    margin: 28px 3px 0;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    padding: 0 var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    color: var(--text);
    font-size: var(--text-xs);
    pointer-events: none;
  }
  .nbar.quick {
    pointer-events: auto;
  }
  .nbar .in {
    width: 100%;
    min-height: 16px;
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-weight: var(--weight-strong);
    box-shadow: none;
  }
  .nbar .in.ph,
  .nbar .in::placeholder {
    color: var(--text-tertiary);
    font-weight: 500;
  }
  .time {
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
  }
  .title {
    font-weight: var(--weight-medium);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .more {
    align-self: flex-start;
    font-size: var(--text-xs);
    padding: 0 var(--space-2);
  }
</style>
