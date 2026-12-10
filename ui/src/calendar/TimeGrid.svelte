<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import type { Occurrence } from "../bridge";
  import { autoScrollSpeed } from "../lib/dragSelect";
  import { IS_MAC } from "../lib/shortcuts";
  import { addDays, isAllDayLike, layoutDay, minutesInto, onDay, sameDay, type WorkHours } from "./dates";
  import { DAY_SECONDS, columnAt, createRange, daysText, extendRange, lengthText, passedThreshold, pixelsToMinutes, resizeRange, shiftMs, shiftText, spanLabel, spanRange } from "./direct";
  import {
    COMMIT_AFTER_MS,
    NO_EDIT,
    applyStep,
    dayBounds,
    editSeconds,
    eventKeyStep,
    firstSlot,
    isNoEdit,
    isPlainArrow,
    moveSlot,
    nextInOrder,
    nextStop,
    timedBounds,
    type KeyBounds,
    type KeyEdit,
    type KeyStep,
    type Slot,
  } from "./directKeys";
  import { PendingMarks } from "./pendingMark";
  import {
    DAY_EVENT_START,
    clickSlot,
    dayRange,
    emptyMenu,
    hintFits,
    inSlot,
    isMenuKey,
    shiftClickSlot,
    slotHint,
    startsEvent,
  } from "./emptyTime";
  import ContextMenu, { type MenuItem } from "../lib/ContextMenu.svelte";
  import DragTip from "./DragTip.svelte";
  import KeyHint from "./KeyHint.svelte";
  import QuickStrip from "./QuickStrip.svelte";

  /**
   * The day, work week and week views: an all-day row over a time grid with
   * one column per day, off-hours shading and the current-time line. Events
   * that overlap share the column. Dragging an event moves it in steps of 15
   * minutes, and to another day; Option (Ctrl outside macOS) copies it; its top
   * and bottom edges change its length; dragging on empty time makes a new
   * event with its title typed in place; a double-click on an empty slot opens
   * the editor (card ux-114, "Rules for every drag on the calendar"). The
   * all-day row takes the same drags by whole days: dragging on empty space
   * makes an all-day event, the left and right edges of a bar extend or
   * shorten it, and dragging the bar moves it (slice 2). A plain click on
   * empty time selects its half hour, Shift+click extends it within the day,
   * typing or Enter starts an event there, and a right-click opens the menu of
   * empty time; the all-day row selects whole days the same way (card ux-117).
   */
  let {
    days,
    occurrences,
    now,
    workHours,
    selectedKey,
    keyOf,
    styleOf,
    accountOf,
    canMove,
    canCopy = false,
    readOnlyName,
    quickCalendars = [],
    quickCalendarId = null,
    onselect,
    onopen,
    onmenu,
    oncreate,
    onmove,
    oncopy,
    onresize,
    onquickcreate,
    onnewmeeting,
  }: {
    days: Date[];
    occurrences: Occurrence[];
    now: number;
    workHours: WorkHours;
    selectedKey: string | null;
    keyOf: (o: Occurrence) => string;
    /** The custom properties (`--c`, `--c-soft`, `--c-text`) of the event's calendar. */
    styleOf: (o: Occurrence) => string;
    /** With several accounts on the grid (D50): the event's account, shown on a line of its own. */
    accountOf?: (o: Occurrence) => { name: string; style: string } | null;
    canMove: (o: Occurrence) => boolean;
    /** Some calendar takes a copy: Option-drag copies out of a read-only calendar. */
    canCopy?: boolean;
    /** The name of the event's calendar, for "Can't move: … is read-only". */
    readOnlyName?: (o: Occurrence) => string;
    /** The calendars a new event may go to; none: dragging on empty time does nothing. */
    quickCalendars?: { id: number; name: string; group: string | null }[];
    /** The calendar a new event goes to first (card ux-89). */
    quickCalendarId?: number | null;
    onselect: (o: Occurrence, anchor: HTMLElement) => void;
    onopen: (o: Occurrence) => void;
    /** The editor for a new event; `title` and `calendarId` come from the quick-create strip's More options. */
    oncreate: (start: Date, end: Date, allDay: boolean, title?: string, calendarId?: number) => void;
    onmove: (o: Occurrence, deltaSeconds: number) => void;
    /** A copy of the event, `deltaSeconds` later (negative: earlier). */
    oncopy?: (o: Occurrence, deltaSeconds: number) => void;
    /** A change of length: how far the start and the end moved, in seconds. */
    onresize?: (o: Occurrence, startDeltaSeconds: number, endDeltaSeconds: number) => void;
    /** Enter in the title field of a block made by dragging; `allDay` for a bar made in the all-day row (`end` is midnight after the last day). */
    onquickcreate?: (start: Date, end: Date, title: string, calendarId: number, allDay: boolean) => void;
    /** Opens the event's context menu at a point (right-click, Shift+F10 or the Menu key; card ux-112). */
    onmenu?: (o: Occurrence, x: number, y: number) => void;
    /** New meeting in the menu of empty time: the editor with these times, the attendees field focused (card ux-117). */
    onnewmeeting?: (start: Date, end: Date, allDay: boolean) => void;
  } = $props();

  /** The context menu of an event: at the pointer, or under the event when a key opened it. */
  function menuAt(e: MouseEvent | KeyboardEvent, o: Occurrence) {
    if (!onmenu) return;
    e.preventDefault();
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    if (e instanceof MouseEvent && e.type === "contextmenu") onmenu(o, e.clientX, e.clientY);
    else onmenu(o, box.left, box.bottom);
  }
  const menuKey = (e: KeyboardEvent) => e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey);

  const HOUR = 48;
  const SNAP = 15;
  let scroller = $state<HTMLDivElement | null>(null);
  let gridEl = $state<HTMLDivElement | null>(null);
  let alldayEl = $state<HTMLDivElement | null>(null);
  let adEl = $state<HTMLDivElement | null>(null);
  let columnsEl = $state<HTMLDivElement | null>(null);

  // The width the time grid's scroll bar takes from the day columns: none
  // with overlay scroll bars (a trackpad), about 13 px with scroll bars that
  // take room (a mouse, or "Always" in macOS settings). The day headings and
  // the all-day row give up the same width, so that they stay over the day
  // columns (card rel-08).
  let barWidth = $state(0);
  $effect(() => {
    const el = scroller;
    if (!el) return;
    const measure = () => {
      barWidth = Math.max(0, el.offsetWidth - el.clientWidth);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  });

  // The pending mark shows only after a change has waited two seconds (card
  // ux-116): one timer for the grid, and a redraw only when the set of marked
  // events changes.
  const pendingMarks = new PendingMarks();
  let markedKeys = $state<string[]>([]);
  let markTimer = 0;
  $effect(() => {
    const keys = occurrences.filter((o) => o.pending).map((o) => keyOf(o));
    untrack(() => {
      window.clearTimeout(markTimer);
      const run = (list: string[]) => {
        const { shown, nextIn } = pendingMarks.update(list, Date.now());
        if (shown.length !== markedKeys.length || shown.some((k, i) => k !== markedKeys[i])) markedKeys = shown;
        if (nextIn !== null) markTimer = window.setTimeout(() => run(list), nextIn);
      };
      run(keys);
    });
    return () => window.clearTimeout(markTimer);
  });

  const timed = $derived(occurrences.filter((o) => !isAllDayLike(o)));
  const allDay = $derived(
    occurrences
      .filter(isAllDayLike)
      .map((o) => {
        const first = days.findIndex((d) => onDay(o, d));
        let last = first;
        for (let next = days[last + 1]; next && onDay(o, next); next = days[last + 1]) last++;
        return { o, first, last };
      })
      .filter((x) => x.first !== -1),
  );
  const perDay = $derived(days.map((d) => layoutDay(timed.filter((o) => onDay(o, d)), d)));
  const todayIndex = $derived(days.findIndex((d) => sameDay(d, new Date(now))));
  const hours = Array.from({ length: 24 }, (_, h) => h);

  onMount(() => {
    // Open at the start of the working day, as Outlook does.
    if (scroller) scroller.scrollTop = Math.max(0, (workHours.start / 60 - 0.5) * HOUR);
  });

  function label(h: number): string {
    return new Date(2000, 0, 1, h).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  function time(t: number): string {
    return new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  // ---- direct manipulation (card ux-114) --------------------------------------
  //
  // One gesture at a time, tracked from the window's pointer events so it
  // survives leaving the element it began on: move, copy (Option, or Ctrl
  // outside macOS), resize by the top or bottom edge, and create by dragging
  // on empty time. Positions are read from the columns' box, so scrolling the
  // grid keeps them right. Nothing is written until the pointer is released
  // inside the grid.

  type Kind = "move" | "top" | "bottom" | "create" | "admove" | "adleft" | "adright" | "adcreate";
  const isAd = (k: Kind): k is "admove" | "adleft" | "adright" | "adcreate" => k.startsWith("ad");
  interface Gesture {
    kind: Kind;
    /** The event, for every kind but create. */
    o: Occurrence | null;
    key: string;
    /** The element a click selects from. */
    el: HTMLElement | null;
    /** The column the press was in. */
    day: number;
    /** An all-day bar's first and last column in the view. */
    first: number;
    last: number;
    /** Client position at the press and now. */
    x0: number;
    y0: number;
    x: number;
    y: number;
    moved: boolean;
    /** Copy modifier held now. */
    copy: boolean;
    /** The pointer is outside the grid: release cancels. */
    outside: boolean;
    /** Shift was held at the press: a click extends the selection (card ux-117). */
    shift: boolean;
    /** The selection when the press began, for a click that extends it. */
    prev: Selection;
  }

  let g = $state<Gesture | null>(null);
  /** The element holding the gesture's pointer capture, released when the gesture ends (Escape ends it before the button is up). */
  let captured: { el: HTMLElement; id: number } | null = null;
  /** Bumped when the grid scrolls: the previews read the columns' box, which moves. */
  let scrollTick = $state(0);
  let raf = 0;

  /** The block made by dragging on empty time, with its title field, until Enter, Esc or a click elsewhere. */
  let quick = $state<{
    day: number;
    start: number;
    end: number;
    title: string;
    calendarId: number;
    left: number;
    top: number;
    /** The columns of a bar made in the all-day row; null for a block in the time grid. */
    ad: { first: number; last: number } | null;
    /** The selection the block was started from: Escape gives it back (card ux-117). */
    from: Selection | null;
  } | null>(null);
  let quickInput = $state<HTMLInputElement | null>(null);

  const canCreate = $derived(quickCalendars.length > 0);
  const copyKey = (e: { altKey: boolean; ctrlKey: boolean }) => (IS_MAC ? e.altKey : e.ctrlKey);
  const copyName = IS_MAC ? "Option" : "Ctrl";

  /** Minutes into the grid's first day-column at a client y (0 to 1440). */
  function minutesAt(clientY: number): number {
    const box = columnsEl?.getBoundingClientRect();
    return box ? ((clientY - box.top) / HOUR) * 60 : 0;
  }

  function dayAt(clientX: number): number {
    const box = columnsEl?.getBoundingClientRect();
    return box ? columnAt(clientX - box.left, box.width, days.length) : 0;
  }

  /** The time axis of one gesture, derived from the pointer and the grid's box. */
  const live = $derived.by(() => {
    void scrollTick;
    if (!g || !g.moved || !columnsEl || isAd(g.kind)) return null;
    const box = columnsEl.getBoundingClientRect();
    const colW = box.width / days.length;
    const day = days[g.day];
    if (!day) return null;
    const copying = g.kind === "move" && g.copy && canCopy && g.o !== null;
    const denied = g.kind === "move" && g.o !== null && !canMove(g.o) && !copying;
    const base = { colW, box, copying, denied, was: null as { start: number; end: number } | null };
    if (g.kind === "create") {
      const r = createRange(minutesAt(g.y0), minutesAt(g.y));
      return { ...base, kind: "create" as const, day: g.day, start: r.start, end: r.end, shiftDays: 0, shiftMin: 0 };
    }
    const o = g.o!;
    const s = minutesInto(o.start, day);
    const e = minutesInto(o.end, day);
    if (g.kind === "move") {
      const shiftDays = dayAt(g.x) - g.day;
      const shiftMin = pixelsToMinutes(g.y - g.y0, HOUR);
      return { ...base, kind: "move" as const, day: g.day + shiftDays, start: s + shiftMin, end: e + shiftMin, shiftDays, shiftMin, was: { start: s, end: e } };
    }
    const r = resizeRange(g.kind, s, e, minutesAt(g.y));
    return { ...base, kind: g.kind, day: g.day, start: r.start, end: r.end, shiftDays: 0, shiftMin: 0, was: { start: s, end: e } };
  });

  const resizing = $derived(live && (live.kind === "top" || live.kind === "bottom") ? g : null);

  /** What the lifted block of a moving event is shifted by, in pixels. */
  const liftOffset = $derived(live && live.kind === "move" ? { x: live.shiftDays * live.colW, y: (live.shiftMin / 60) * HOUR } : null);

  // ---- the all-day row: the same gestures by whole days ------------------------

  function adDayAt(clientX: number): number {
    const box = adEl?.getBoundingClientRect();
    return box ? columnAt(clientX - box.left, adEl?.clientWidth ?? box.width, days.length) : 0;
  }

  const dayOf = (i: number) => addDays(days[0] ?? new Date(), i);

  /** The columns of the bar being made, moved or extended, from the pointer. */
  const liveAd = $derived.by(() => {
    if (!g && kb?.ad) {
      // Keys: the bar where the pending change puts it.
      const was = { first: kb.first, last: kb.last };
      const shift = kb.edit.days;
      return { kind: kb.edit.length !== 0 ? ("adright" as const) : ("admove" as const), first: kb.first + shift, last: kb.last + shift + kb.edit.length, shift, copying: false, denied: false, was };
    }
    if (!g || !g.moved || !isAd(g.kind) || !adEl) return null;
    const here = adDayAt(g.x);
    const copying = g.kind === "admove" && g.copy && canCopy && g.o !== null;
    const denied = g.kind === "admove" && g.o !== null && !canMove(g.o) && !copying;
    const was = { first: g.first, last: g.last };
    if (g.kind === "adcreate") return { kind: g.kind, ...spanRange(g.day, here), shift: 0, copying, denied, was };
    if (g.kind === "admove") {
      const shift = here - g.day;
      return { kind: g.kind, first: g.first + shift, last: g.last + shift, shift, copying, denied, was };
    }
    const r = extendRange(g.kind === "adleft" ? "left" : "right", g.first, g.last, here, 0, days.length - 1);
    return { kind: g.kind, ...r, shift: 0, copying, denied, was };
  });

  /** What the drag in progress is doing, for the pointer: either row. */
  const lv = $derived(live ?? liveAd);

  /** The live label of the all-day row. */
  const adTip = $derived.by((): { a: string; b?: string } | null => {
    const l = liveAd;
    if (!l || !g) return null;
    if (g.outside) return { a: "Release to cancel" };
    if (l.denied && g.o) {
      return { a: `Can't move: ${readOnlyName?.(g.o) ?? "this calendar"} is read-only.`, b: canCopy ? `${copyName}-drag makes a copy in your calendar.` : undefined };
    }
    const n = l.last - l.first + 1;
    const span = spanLabel(dayOf(l.first), dayOf(l.last));
    if (l.kind === "adcreate") return { a: span, b: `${daysText(n)} · all day` };
    if (l.kind === "adleft" || l.kind === "adright") {
      const wasN = l.was.last - l.was.first + 1;
      return { a: span, b: `${daysText(n)}${n !== wasN ? ` (was ${wasN})` : ""}` };
    }
    if (l.copying) return { a: `Copy · ${span}` };
    return { a: span, b: l.shift !== 0 ? `Same length, ${shiftText(l.shift, 0)}` : undefined };
  });

  const adTipAt = $derived.by(() => {
    if (!adTip || !g || !alldayEl) return null;
    const box = alldayEl.getBoundingClientRect();
    const x = g.x - box.left;
    const flip = x > box.width - 220;
    return { left: flip ? x - 14 : x + 14, flip };
  });

  function at(day: number, minutes: number): number {
    const d = new Date(days[Math.min(Math.max(day, 0), days.length - 1)] ?? days[0]!);
    d.setHours(0, minutes, 0, 0);
    return d.getTime();
  }

  function dayLabel(ms: number): string {
    return new Date(ms).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  }

  /** The live label beside the pointer: tooltip style, one or two lines. */
  const tipText = $derived.by((): { a: string; b?: string } | null => {
    const l = live;
    if (!l || !g) return null;
    if (g.outside) return { a: "Release to cancel" };
    if (l.denied && g.o) {
      return { a: `Can't move: ${readOnlyName?.(g.o) ?? "this calendar"} is read-only.`, b: canCopy ? `${copyName}-drag makes a copy in your calendar.` : undefined };
    }
    const span = (a: number, b: number) => `${time(at(l.day, a))} – ${time(at(l.day, b))}`;
    if (l.kind === "create") return { a: span(l.start, l.end), b: lengthText(l.end - l.start) };
    if (l.kind === "top" || l.kind === "bottom") {
      const was = l.end - l.start !== l.was!.end - l.was!.start ? ` (was ${lengthText(l.was!.end - l.was!.start)})` : "";
      return { a: span(l.start, l.end), b: `${lengthText(l.end - l.start)}${was}` };
    }
    const when = `${dayLabel(at(l.day, l.start))} · ${span(l.start, l.end)}`;
    if (l.copying) return { a: `Copy · ${when}` };
    return { a: when, b: shiftText(l.shiftDays, l.shiftMin) || undefined };
  });

  /** Where the label sits, in pixels inside the columns: beside the pointer. */
  const labelAt = $derived.by(() => {
    void scrollTick;
    if (!tipText || !g || !live) return null;
    const x = g.x - live.box.left;
    const y = g.y - live.box.top;
    const flip = x > live.box.width - 220;
    return { left: flip ? x - 14 : x + 14, top: Math.max(0, y - 10), flip };
  });

  /** The two times being chosen, marked in the hour gutter. */
  const marks = $derived.by(() => {
    const k = kbLive;
    if (k) return [k.start, k.end].map((v) => ({ top: (v / 60) * HOUR, text: time(at(k.day, v)) }));
    const l = live;
    if (!l || !g || g.outside || l.denied) return [];
    const m: { top: number; text: string }[] = [];
    for (const v of [l.start, l.end]) if (v >= 0 && v <= 1440) m.push({ top: (v / 60) * HOUR, text: time(at(l.day, v)) });
    return m;
  });

  function begin(kind: Kind, e: PointerEvent, o: Occurrence | null, day: number, el: HTMLElement | null, first = 0, last = 0) {
    if (e.button !== 0) return;
    quick = null;
    const prev: Selection = { slot, anchor, ad: adSel };
    clearSelection();
    fromKeys = false;
    g = { kind, o, key: o ? keyOf(o) : "", el, day, first, last, x0: e.clientX, y0: e.clientY, x: e.clientX, y: e.clientY, moved: false, copy: copyKey(e), outside: false, shift: e.shiftKey, prev };
    try {
      const el = e.currentTarget as HTMLElement;
      el.setPointerCapture(e.pointerId);
      captured = { el, id: e.pointerId };
    } catch {
      // A pointer the browser no longer tracks; the window's listeners still end the gesture.
    }
    window.addEventListener("pointermove", track);
    window.addEventListener("pointerup", finish);
    window.addEventListener("pointercancel", cancelGesture);
    window.addEventListener("keydown", gestureKey, true);
    window.addEventListener("keyup", gestureKey, true);
    raf = requestAnimationFrame(autoscroll);
  }

  function end() {
    g = null;
    if (captured?.el.hasPointerCapture(captured.id)) captured.el.releasePointerCapture(captured.id);
    captured = null;
    cancelAnimationFrame(raf);
    window.removeEventListener("pointermove", track);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", cancelGesture);
    window.removeEventListener("keydown", gestureKey, true);
    window.removeEventListener("keyup", gestureKey, true);
  }

  function inside(x: number, y: number): boolean {
    const r = (g && isAd(g.kind) ? gridEl : scroller)?.getBoundingClientRect();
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

  function cancelGesture() {
    end();
  }

  /** Scrolls the grid while the pointer is in the band at its top or bottom edge. */
  function autoscroll() {
    if (!g) return;
    const r = scroller?.getBoundingClientRect();
    if (r && scroller && g.moved && !isAd(g.kind) && inside(g.x, g.y)) {
      const v = autoScrollSpeed(g.y, r.top, r.bottom);
      if (v !== 0) scroller.scrollTop += v;
    }
    raf = requestAnimationFrame(autoscroll);
  }

  function finish(e: PointerEvent) {
    const cur = g;
    const l = live;
    const la = liveAd;
    end();
    if (!cur) return;
    if (!cur.moved) {
      if (cur.o && cur.el) onselect(cur.o, cur.el);
      else if (cur.kind === "create") selectAt(cur.day, minutesAt(cur.y0), cur.shift, cur.prev);
      else if (cur.kind === "adcreate") selectDay(cur.day, cur.shift, cur.prev);
      return;
    }
    if (isAd(cur.kind)) {
      finishAd(cur, la);
      return;
    }
    if (cur.outside || !l || l.denied) return;
    if (cur.kind === "create") {
      void openQuick(l.day, l.start, l.end);
      return;
    }
    const o = cur.o!;
    if (cur.kind === "move") {
      const delta = l.shiftDays * 86_400 + l.shiftMin * 60;
      if (delta === 0) return;
      if (l.copying) oncopy?.(o, delta);
      else onmove(o, delta);
      return;
    }
    const was = l.was!;
    const s = (l.start - was.start) * 60;
    const d = (l.end - was.end) * 60;
    if (s !== 0 || d !== 0) onresize?.(o, s, d);
  }

  /** Releases a drag in the all-day row. */
  function finishAd(cur: Gesture, l: typeof liveAd) {
    if (cur.outside || !l || l.denied) return;
    // A drag inside one day makes nothing; the double-click makes a one-day event.
    if (cur.kind === "adcreate") {
      if (l.last > l.first) openQuickAd(l.first, l.last);
      return;
    }
    const o = cur.o!;
    if (cur.kind === "admove") {
      if (l.shift === 0) return;
      if (l.copying) oncopy?.(o, l.shift * DAY_SECONDS);
      else onmove(o, l.shift * DAY_SECONDS);
      return;
    }
    const s = (l.first - l.was.first) * DAY_SECONDS;
    const d = (l.last - l.was.last) * DAY_SECONDS;
    if (s !== 0 || d !== 0) onresize?.(o, s, d);
  }

  function adDown(e: PointerEvent, a: { o: Occurrence; first: number; last: number }) {
    begin("admove", e, a.o, adDayAt(e.clientX), e.currentTarget as HTMLElement, a.first, a.last);
  }

  function adEdge(e: PointerEvent, which: "adleft" | "adright", a: { o: Occurrence; first: number; last: number }) {
    e.stopPropagation();
    begin(which, e, a.o, which === "adleft" ? a.first : a.last, e.currentTarget as HTMLElement, a.first, a.last);
  }

  function pressAdEmpty(e: PointerEvent) {
    if (e.target !== e.currentTarget) return;
    // The row is outside the focusable grid: a press would move the focus away and drop the selection (card ux-117).
    e.preventDefault();
    // Without a calendar to write to, a click still selects (for the keys) but nothing is dragged.
    if (!canCreate) {
      if (e.button === 0) selectDay(adDayAt(e.clientX), e.shiftKey, { slot, anchor, ad: adSel });
      return;
    }
    begin("adcreate", e, null, adDayAt(e.clientX), null);
  }

  async function openQuickAd(first: number, last: number, from: Selection | null = null, text = "") {
    const STRIP = 316;
    const width = adEl?.clientWidth ?? 0;
    const left = (first / days.length) * width + (alldayEl && adEl ? adEl.getBoundingClientRect().left - alldayEl.getBoundingClientRect().left : 0);
    quick = {
      day: first,
      start: 0,
      end: 0,
      title: "",
      calendarId: quickCalendarId ?? quickCalendars[0]?.id ?? 0,
      left: Math.max(0, Math.min(left, (alldayEl?.clientWidth ?? width) - STRIP)),
      top: 0,
      ad: { first, last },
      from,
    };
    if (text) quick.title = text;
    await tick();
    quickInput?.focus();
    if (text) quickInput?.setSelectionRange(text.length, text.length);
  }

  function down(e: PointerEvent, o: Occurrence, day: number) {
    begin("move", e, o, day, e.currentTarget as HTMLElement);
  }

  function edge(e: PointerEvent, which: "top" | "bottom", o: Occurrence, day: number) {
    e.stopPropagation();
    begin(which, e, o, day, e.currentTarget as HTMLElement);
  }

  function pressEmpty(e: PointerEvent, day: number) {
    if (e.target !== e.currentTarget) return;
    if (!canCreate) {
      if (e.button === 0) selectAt(day, minutesAt(e.clientY), e.shiftKey, { slot, anchor, ad: adSel });
      return;
    }
    begin("create", e, null, day, null);
  }

  async function openQuick(day: number, start: number, end: number, from: Selection | null = null) {
    const box = columnsEl?.getBoundingClientRect();
    const width = columnsEl?.clientWidth ?? 0;
    const STRIP = 316;
    const colLeft = (day / days.length) * width;
    const top = (end / 60) * HOUR + 6;
    quick = {
      day,
      start,
      end,
      title: "",
      calendarId: quickCalendarId ?? quickCalendars[0]?.id ?? 0,
      left: Math.max(0, Math.min(colLeft, width - STRIP)),
      top: box && top + 84 > 24 * HOUR ? (start / 60) * HOUR - 90 : top,
      ad: null,
      from,
    };
    await tick();
    quickInput?.focus();
  }

  function quickDates(q: NonNullable<typeof quick>): [Date, Date] {
    if (q.ad) return [new Date(at(q.ad.first, 0)), addDays(new Date(at(q.ad.last, 0)), 1)];
    return [new Date(at(q.day, q.start)), new Date(at(q.day, q.end))];
  }

  function saveQuick() {
    const q = quick;
    if (!q || q.title.trim() === "") return;
    quick = null;
    backToGrid();
    const [s, e] = quickDates(q);
    onquickcreate?.(s, e, q.title.trim(), q.calendarId, q.ad !== null);
  }

  function moreOptions() {
    const q = quick;
    if (!q) return;
    quick = null;
    const [s, e] = quickDates(q);
    oncreate(s, e, q.ad !== null, q.title.trim(), q.calendarId);
  }

  function quickKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      const from = quick?.from ?? null;
      quick = null;
      if (from) {
        slot = from.slot;
        anchor = from.anchor;
        adSel = from.ad;
      }
      backToGrid();
    } else if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
      e.preventDefault();
      saveQuick();
    }
  }

  /** A press outside the block and its strip: a typed title is saved (as Apple Calendar does), an empty one is dropped. */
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

  // The period changed: a block that was waiting for its title belongs to the old one.
  $effect(() => {
    void days;
    quick = null;
  });

  onDestroy(() => {
    end();
    commitKb(false);
  });

  // ---- keys (card ux-114, slice 3) -------------------------------------------------
  //
  // Option+Up and Down move the focused event 15 minutes, Cmd+Option+Left and
  // Right a day (Ctrl+Alt elsewhere; Option+Left and Right already change the
  // period), Shift+Option+Up and Down change its end. A run of key presses is
  // one pending change, drawn on the grid at once and saved once, after
  // COMMIT_AFTER_MS without a key or when the focus leaves the event: one
  // queued change and one Undo. Escape puts the event back. The arrow keys move
  // the focus between events and, on the grid itself, a cursor over free time.

  interface KeyMove {
    key: string;
    o: Occurrence;
    /** The column of a timed event. */
    day: number;
    ad: boolean;
    /** The columns of an all-day bar. */
    first: number;
    last: number;
    edit: KeyEdit;
    bounds: KeyBounds;
  }
  let kb = $state<KeyMove | null>(null);
  let kbTimer = 0;
  /** The selected free time: the keys' cursor, or the half hour (or range of one day) a click chose (card ux-117). */
  let slot = $state<Slot | null>(null);
  /** What a screen reader hears after each key. */
  let announced = $state("");
  /** The event to give the focus back after its change was saved and the grid redrawn. */
  let refocus: string | null = null;
  let refocusTimer = 0;
  /** The title block was opened with the keys: Esc or Enter gives the focus back to the grid. */
  let fromKeys = false;

  const title = (o: Occurrence) => o.title || "(No title)";

  /** The pending change as the times it would give, for the label and the announcement. */
  const kbTimes = $derived.by(() => {
    if (!kb) return null;
    const { startBy, endBy } = editSeconds(kb.edit, kb.ad ? "allday" : "timed");
    return { start: shiftMs(kb.o.start, startBy), end: shiftMs(kb.o.end, endBy) };
  });

  function kbText(k: KeyMove, t: { start: number; end: number }): string {
    if (k.ad) return `${title(k.o)}, ${spanLabel(new Date(t.start), new Date(t.end - 1))}`;
    return `${title(k.o)}, ${new Date(t.start).toLocaleDateString(undefined, { weekday: "long" })} ${time(t.start)} to ${time(t.end)}`;
  }

  /** The pending change of a timed event as a column and minutes, for drawing. */
  const kbLive = $derived.by(() => {
    if (!kb || kb.ad) return null;
    const start = kb.bounds.start + kb.edit.minutes;
    return { day: kb.day + kb.edit.days, start, end: kb.bounds.end + kb.edit.minutes + kb.edit.length };
  });

  function keyStep(step: KeyStep, o: Occurrence, day: number, bar: { first: number; last: number } | null) {
    const key = keyOf(o);
    if (!canMove(o)) {
      announced = `Can't move: ${readOnlyName?.(o) ?? "this calendar"} is read-only.`;
      return;
    }
    if (kb && kb.key !== key) commitKb(false);
    quick = null;
    let cur = kb;
    if (!cur) {
      const d = days[day] ?? days[0]!;
      const s = minutesInto(o.start, d);
      const e = minutesInto(o.end, d);
      const bounds = bar ? dayBounds(bar.last - bar.first + 1) : { ...timedBounds(s, e), max: s >= 0 && e <= 1440 ? 1440 : Infinity };
      cur = { key, o, day, ad: bar !== null, first: bar?.first ?? 0, last: bar?.last ?? 0, edit: NO_EDIT, bounds };
    }
    const edit = applyStep(cur.edit, step, cur.bounds);
    window.clearTimeout(kbTimer);
    if (isNoEdit(edit)) {
      kb = null;
      announced = `${title(o)}, back where it was`;
      return;
    }
    kb = { ...cur, edit };
    kbTimer = window.setTimeout(() => commitKb(true), COMMIT_AFTER_MS);
    const t = kbTimes;
    if (t) announced = kbText(kb, t);
  }

  /** Saves the pending change: one move, or one change of length when the end moved too. */
  function commitKb(restoreFocus: boolean) {
    window.clearTimeout(kbTimer);
    const k = kb;
    kb = null;
    if (!k || isNoEdit(k.edit)) return;
    const { startBy, endBy } = editSeconds(k.edit, k.ad ? "allday" : "timed");
    if (restoreFocus) {
      refocus = k.key;
      window.clearTimeout(refocusTimer);
      refocusTimer = window.setTimeout(() => (refocus = null), 8000);
    }
    if (k.edit.length !== 0 && onresize) onresize(k.o, startBy, endBy);
    else onmove(k.o, startBy);
  }

  function cancelKb(o: Occurrence) {
    window.clearTimeout(kbTimer);
    kb = null;
    announced = `${title(o)}, put back`;
  }

  /** After the change was saved the event may be drawn in another column: the focus follows it. */
  $effect(() => {
    void occurrences;
    const key = refocus;
    if (!key) return;
    void tick().then(() => {
      const now = document.activeElement;
      if (refocus !== key || (now && now !== document.body && !gridEl?.contains(now))) return;
      const el = gridEl?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`);
      if (el) {
        refocus = null;
        el.focus();
      }
    });
  });

  // The period changed under a pending change: save it for the event it belongs to.
  $effect(() => {
    void days;
    untrack(() => {
      commitKb(false);
      clearSelection();
      slotMenu = null;
    });
  });

  function focusKey(key: string) {
    gridEl?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus();
  }

  /** Keys on a focused event: the move and length keys, Escape, and the arrow keys between events. */
  function eventKey(e: KeyboardEvent, o: Occurrence, day: number, bar: { first: number; last: number } | null) {
    if (e.key === "Escape" && kb?.key === keyOf(o)) {
      e.preventDefault();
      e.stopPropagation();
      cancelKb(o);
      return;
    }
    const step = eventKeyStep(e, IS_MAC, bar ? "allday" : "timed");
    if (step) {
      e.preventDefault();
      e.stopPropagation();
      keyStep(step, o, day, bar);
    } else if (isPlainArrow(e)) {
      e.preventDefault();
      const key = keyOf(o);
      const to = bar
        ? nextInOrder(allDay.map((a) => keyOf(a.o)), key, e.key)
        : nextStop(perDay.flatMap((list, i) => list.map((p) => ({ key: keyOf(p.item), day: i, start: p.top }))), key, e.key);
      if (to) focusKey(to);
    }
  }

  const hintText = (allDay: boolean) => (canCreate ? `. Type to add ${allDay ? "an all-day event" : "an event"}, or press Enter.` : "");

  function slotText(s: Slot): string {
    const day = new Date(at(s.day, s.start)).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
    return `${day}, ${time(at(s.day, s.start))} to ${time(at(s.day, s.end))}, empty${hintText(false)}`;
  }

  // ---- selecting empty time with the pointer (card ux-117) --------------------------
  //
  // One selection for the pointer and the keys: a click puts the slot cursor
  // where the pointer is and the arrow keys go on from there. A click never
  // writes; typing, Enter, a double-click or a menu command starts an event.

  interface Selection {
    slot: Slot | null;
    /** Where a Shift+click extends from: the slot a plain click chose. */
    anchor: Slot | null;
    ad: { anchor: number; first: number; last: number } | null;
  }
  let anchor: Slot | null = null;
  /** The days selected in the all-day row. */
  let adSel = $state<{ anchor: number; first: number; last: number } | null>(null);
  /** The menu of empty time, at a point, for the selected slot or days. */
  let slotMenu = $state<{ x: number; y: number; place: "timed" | "allday" } | null>(null);

  function clearSelection() {
    slot = null;
    anchor = null;
    adSel = null;
  }

  function focusGrid() {
    if (document.activeElement !== scroller) scroller?.focus({ preventScroll: true });
  }

  function selectAt(day: number, minutes: number, shift: boolean, prev: Selection) {
    let s: Slot;
    if (shift) {
      s = shiftClickSlot(prev.anchor, prev.slot, day, minutes);
      anchor = prev.anchor && prev.anchor.day === day ? prev.anchor : s;
    } else if (inSlot(prev.slot, day, minutes)) {
      // A click on the selection again changes nothing.
      s = prev.slot!;
      anchor = prev.anchor;
    } else {
      s = clickSlot(day, minutes);
      anchor = s;
    }
    slot = s;
    adSel = null;
    announced = slotText(s);
    focusGrid();
  }

  function selectDay(day: number, shift: boolean, prev: Selection) {
    const r = dayRange(prev.ad?.anchor ?? null, day, shift);
    slot = null;
    anchor = null;
    adSel = r;
    announced = `${spanLabel(dayOf(r.first), dayOf(r.last))}, all day, empty${hintText(true)}`;
    focusGrid();
  }

  /** Right-click on empty time: the slot under the pointer is selected first (a range it is inside stays), then the menu opens there. */
  function emptyMenuAt(e: MouseEvent, day: number) {
    if (e.target !== e.currentTarget) return;
    e.preventDefault();
    quick = null;
    const minutes = minutesAt(e.clientY);
    if (!inSlot(slot, day, minutes)) selectAt(day, minutes, false, { slot: null, anchor: null, ad: null });
    focusGrid();
    slotMenu = { x: e.clientX, y: e.clientY, place: "timed" };
  }

  function adMenuAt(e: MouseEvent) {
    if (e.target !== e.currentTarget) return;
    e.preventDefault();
    quick = null;
    const day = adDayAt(e.clientX);
    if (!adSel || day < adSel.first || day > adSel.last) selectDay(day, false, { slot: null, anchor: null, ad: null });
    focusGrid();
    slotMenu = { x: e.clientX, y: e.clientY, place: "allday" };
  }

  /** Shift+F10 or the Menu key on the selection: the menu at its bottom-left corner. */
  function menuFromKey() {
    const el = gridEl?.querySelector<HTMLElement>(adSel ? ".adsel" : ".slotcur");
    const box = el?.getBoundingClientRect();
    if (!box) return;
    slotMenu = { x: box.left, y: box.bottom, place: adSel ? "allday" : "timed" };
  }

  const MENU_ICON = { event: "calendarAdd", allday: "calendarAllDay", meeting: "meeting" } as const;

  const slotMenuItems = $derived.by((): MenuItem[] => {
    const m = slotMenu;
    if (!m) return [];
    const model =
      m.place === "timed" && slot
        ? emptyMenu("timed", { day: dayOf(slot.day), start: slot.start, end: slot.end, writable: canCreate })
        : m.place === "allday" && adSel
          ? emptyMenu("allday", { day: dayOf(adSel.first), lastDay: dayOf(adSel.last), writable: canCreate })
          : null;
    if (!model) return [];
    return [
      { label: model.heading, heading: true, onselect: () => {} },
      ...model.rows.map((r) => ({
        label: r.label,
        icon: MENU_ICON[r.command],
        hint: r.primary ? "↩" : undefined,
        disabled: model.disabled,
        onselect: () => runMenu(m.place, r.command),
      })),
    ];
  });

  function runMenu(place: "timed" | "allday", command: "event" | "allday" | "meeting") {
    const from: Selection = { slot, anchor, ad: adSel };
    slotMenu = null;
    if (place === "timed" && slot) {
      const s = slot;
      if (command === "event") void createFromSlot(s, "");
      else if (command === "allday") {
        fromKeys = true;
        clearSelection();
        void openQuickAd(s.day, s.day, from);
      } else {
        clearSelection();
        onnewmeeting?.(new Date(at(s.day, s.start)), new Date(at(s.day, s.end)), false);
      }
    } else if (place === "allday" && adSel) {
      const a = adSel;
      if (command === "allday") {
        fromKeys = true;
        clearSelection();
        void openQuickAd(a.first, a.last, from);
      } else if (command === "event") {
        void createFromSlot({ day: a.first, start: DAY_EVENT_START, end: DAY_EVENT_START + 30 }, "", from);
      } else {
        clearSelection();
        onnewmeeting?.(new Date(at(a.first, 0)), addDays(new Date(at(a.last, 0)), 1), true);
      }
    }
  }

  function closeSlotMenu() {
    slotMenu = null;
    // Closed with Escape or Tab: the keys go on in the grid at once, so a character typed next is not lost.
    if (document.activeElement?.closest('[role="menu"]')) scroller?.focus({ preventScroll: true });
    // A menu closed by a press elsewhere leaves the selection only if the grid kept the focus
    // (after the menu has given the focus back where it came from).
    setTimeout(() =>
      setTimeout(() => {
        if (!quick && !slotMenu && document.activeElement !== scroller) clearSelection();
      }),
    );
  }

  /** Keys on the grid itself: the cursor over free time, Enter or a character to start an event on it. */
  function gridKey(e: KeyboardEvent) {
    if (e.target !== scroller || quick) return;
    if (e.key === "Escape") {
      clearSelection();
      return;
    }
    if (isMenuKey(e) && (slot || adSel)) {
      e.preventDefault();
      e.stopPropagation();
      menuFromKey();
      return;
    }
    if (adSel && canCreate && startsEvent(e)) {
      e.preventDefault();
      e.stopPropagation();
      const from: Selection = { slot, anchor, ad: adSel };
      fromKeys = true;
      clearSelection();
      void openQuickAd(from.ad!.first, from.ad!.last, from, e.key === "Enter" ? "" : e.key);
      return;
    }
    const base = slot ?? firstSlot(adSel ? adSel.first : todayIndex >= 0 ? todayIndex : 0, workHours.start);
    const next = moveSlot(base, e, days.length);
    if (next) {
      e.preventDefault();
      e.stopPropagation();
      slot = next;
      anchor = null;
      adSel = null;
      announced = slotText(next);
      void tick().then(() => gridEl?.querySelector(".slotcur")?.scrollIntoView({ block: "nearest" }));
    } else if (slot && canCreate && startsEvent(e)) {
      // Calendars that are all read-only: the slot still moves with the keys, typing starts nothing.
      e.preventDefault();
      e.stopPropagation();
      void createFromSlot(slot, e.key === "Enter" ? "" : e.key);
    }
  }

  async function createFromSlot(s: Slot, first: string, from: Selection = { slot: s, anchor, ad: null }) {
    clearSelection();
    if (!canCreate) {
      oncreate(new Date(at(s.day, s.start)), new Date(at(s.day, s.end)), false);
      return;
    }
    fromKeys = true;
    await openQuick(s.day, s.start, s.end, from);
    if (quick && first) {
      quick.title = first;
      await tick();
      quickInput?.setSelectionRange(first.length, first.length);
    }
  }

  /** Back to the grid after a title typed on a slot was saved or dropped. */
  function backToGrid() {
    if (!fromKeys) return;
    fromKeys = false;
    void tick().then(() => scroller?.focus());
  }

  function slotCreate(e: MouseEvent, day: Date) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const minutes = Math.floor(((e.clientY - box.top) / HOUR) * 2) * 30;
    const start = new Date(day);
    start.setMinutes(minutes);
    oncreate(start, new Date(start.getTime() + 30 * 60_000), false);
  }

  function allDayCreate(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const i = Math.min(days.length - 1, Math.max(0, Math.floor(((e.clientX - box.left) / box.width) * days.length)));
    const day = days[i];
    if (day) oncreate(day, addDays(day, 1), true);
  }

  function offHours(day: Date): { top: number; height: number }[] {
    if (!workHours.days.includes(day.getDay())) return [{ top: 0, height: 24 * HOUR }];
    return [
      { top: 0, height: (workHours.start / 60) * HOUR },
      { top: (workHours.end / 60) * HOUR, height: (24 - workHours.end / 60) * HOUR },
    ];
  }
</script>

<div class="grid" bind:this={gridEl} style:--days={days.length} style:--hour="{HOUR}px" style:--bar="{barWidth}px">
  <div class="head">
    <span class="gutter"></span>
    {#each days as day, i (day.getTime())}
      <span class="dayhead" class:today={i === todayIndex}
        ><span class="dow">{day.toLocaleDateString(undefined, { weekday: "short" })}</span>
        <span class="num">{day.getDate()}</span></span
      >
    {/each}
  </div>
  <div class="allday" bind:this={alldayEl}>
    <span class="gutter label">all day</span>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="allday-items"
      class:creatable={canCreate}
      bind:this={adEl}
      onpointerdown={pressAdEmpty}
      oncontextmenu={adMenuAt}
      ondblclick={(e) => e.target === e.currentTarget && allDayCreate(e)}
    >
      {#each allDay as a (keyOf(a.o))}
        {@const key = keyOf(a.o)}
        {@const mine = (g ? g.key === key && g.moved : kb?.key === key) && liveAd}
        {@const lifted = !!mine && mine.kind !== "adcreate" && !mine.copying && !mine.denied}
        {@const lo = mine && lifted ? Math.min(days.length - 1, Math.max(0, mine.first)) : a.first}
        {@const hi = mine && lifted ? Math.max(lo, Math.min(days.length - 1, mine.last)) : a.last}
        {@const writable = canMove(a.o)}
        {@const startsHere = a.o.start >= (days[a.first]?.getTime() ?? 0)}
        {@const endsHere = a.o.end <= addDays(days[a.last] ?? new Date(0), 1).getTime()}
        {#if lifted}
          <span class="ad-ghost" style={styleOf(a.o)} style:grid-column="{a.first + 1} / {a.last + 2}" aria-hidden="true"></span>
        {/if}
        <button
          class="event allday-event"
          class:writable
          class:lifted
          class:selected={selectedKey === key}
          class:tentative={a.o.myStatus === "tentative" || a.o.showAs === "tentative"}
          class:free={a.o.showAs === "free"}
          class:cancelled={a.o.status === "cancelled"}
          style={styleOf(a.o)}
          style:grid-column="{lo + 1} / {hi + 2}"
          title={a.o.title}
          data-key={key}
          onpointerdown={(e) => adDown(e, a)}
          onclick={(e) => e.detail === 0 && onselect(a.o, e.currentTarget)}
          oncontextmenu={(e) => menuAt(e, a.o)}
          onkeydown={(e) => {
            if (menuKey(e)) menuAt(e, a.o);
            else eventKey(e, a.o, a.first, a);
          }}
          onfocusout={() => kb?.key === key && commitKb(false)}
          ondblclick={() => onopen(a.o)}
        >
          {#if writable && startsHere}<span class="hdl l" data-edge="left" onpointerdown={(e) => adEdge(e, "adleft", a)} aria-hidden="true"></span>{/if}
          <span class="title">{#if a.o.private}<span class="lock" aria-label="Private" title="Private">🔒︎</span>{/if}{a.o.title || "(No title)"}</span>
          {#if writable && endsHere}<span class="hdl r" data-edge="right" onpointerdown={(e) => adEdge(e, "adright", a)} aria-hidden="true"></span>{/if}
        </button>
        {#if mine && mine.copying}
          <span class="event allday-event copy-clone lifted" style={styleOf(a.o)} style:grid-column="{Math.max(0, mine.first) + 1} / {Math.min(days.length - 1, mine.last) + 2}" aria-hidden="true"
            ><span class="title">{a.o.title || "(No title)"}</span></span
          >
        {/if}
      {/each}
      {#if g?.moved && liveAd?.kind === "adcreate" && !g.outside}
        <div class="adnew" data-new-block style:grid-column="{liveAd.first + 1} / {liveAd.last + 2}"><span class="in ph">New all-day event</span></div>
      {/if}
      {#if quick?.ad}
        <div class="adnew" data-quick data-new-block style:grid-column="{quick.ad.first + 1} / {quick.ad.last + 2}">
          <input class="in" bind:this={quickInput} bind:value={quick.title} placeholder="New all-day event" aria-label="Event title" onkeydown={quickKey} />
        </div>
      {/if}
    </div>
    {#if adSel && !quick}
      <!-- Over the row, outside its grid: a placed item would push the bars into other rows. -->
      <span class="adsel" data-adsel style:--first={adSel.first} style:--span={adSel.last - adSel.first + 1} aria-hidden="true"
        >{#if canCreate}<span class="hint">Type to add an all-day event</span>{/if}</span
      >
    {/if}
    {#if adTip && adTipAt}
      <DragTip a={adTip.a} b={adTip.b} left={adTipAt.left} top={alldayEl?.clientHeight ?? 30} flip={adTipAt.flip} />
    {/if}
    {#if quick?.ad}
      <QuickStrip calendars={quickCalendars} bind:calendarId={quick.calendarId} style="left:{quick.left}px;top:{(alldayEl?.clientHeight ?? 30) + 6}px" onmore={moreOptions} onkeydown={quickKey} />
    {/if}
  </div>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="scroll"
    bind:this={scroller}
    onscroll={() => scrollTick++}
    onkeydown={gridKey}
    onblur={() => !slotMenu && clearSelection()}
    tabindex="0"
    role="application"
    aria-label="Time grid. Arrow keys choose a time; Enter or typing adds an event."
  >
    <div class="body" style:height="{24 * HOUR}px">
      <div class="gutter hours">
        {#each hours as h (h)}
          {#if h > 0}<span class="hour" style:top="{h * HOUR}px">{label(h)}</span>{/if}
        {/each}
        {#each marks as m (m.text + m.top)}
          <span class="mark" style:top="{m.top}px">{m.text}</span>
        {/each}
      </div>
      <!-- A block, not a grid: the label and the strip below are placed over the day columns without taking part in their layout. -->
      <div class="columns" bind:this={columnsEl}>
        <div class="days">
        {#each days as day, i (day.getTime())}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="column"
            class:creatable={canCreate}
            onpointerdown={(e) => pressEmpty(e, i)}
            oncontextmenu={(e) => emptyMenuAt(e, i)}
            ondblclick={(e) => e.target === e.currentTarget && slotCreate(e, day)}
          >
            {#each offHours(day) as band, b (b)}
              <span class="off" style:top="{band.top}px" style:height="{band.height}px"></span>
            {/each}
            {#each perDay[i] as p (keyOf(p.item))}
              {@const o = p.item}
              {@const key = keyOf(o)}
              {@const mine = g?.key === key && g.moved}
              {@const dragging = mine && live?.kind === "move" && !live.copying && !live.denied}
              {@const resize = resizing?.key === key && live ? live : null}
              {@const keyed = kb?.key === key ? kbLive : null}
              {@const top = keyed ? (keyed.start / 60) * HOUR : resize ? (resize.start / 60) * HOUR : (p.top / 60) * HOUR}
              {@const height = keyed ? ((keyed.end - keyed.start) / 60) * HOUR : resize ? ((resize.end - resize.start) / 60) * HOUR : ((p.bottom - p.top) / 60) * HOUR}
              {@const writable = canMove(o)}
              {@const startsHere = minutesInto(o.start, day) >= 0}
              {@const endsHere = minutesInto(o.end, day) <= 1440}
              {#if dragging || keyed}
                <span
                  class="ghost"
                  style={styleOf(o)}
                  style:top="{(p.top / 60) * HOUR}px"
                  style:height="{((p.bottom - p.top) / 60) * HOUR - 2}px"
                  style:left="calc({(p.column / p.columns) * 100}% + 2px)"
                  style:width="calc({100 / p.columns}% - 4px)"
                  aria-hidden="true"
                ></span>
              {/if}
              {#if resize}
                {@const was = resize.was!}
                <span
                  class="endline"
                  style={styleOf(o)}
                  style:top="{((resizing?.kind === 'top' ? was.start : was.end) / 60) * HOUR}px"
                  style:left="calc({(p.column / p.columns) * 100}% + 2px)"
                  style:width="calc({100 / p.columns}% - 4px)"
                  aria-hidden="true"
                ></span>
              {/if}
              <button
                class="event timed"
                class:selected={selectedKey === key}
                class:dragging
                class:lifted={dragging || !!resize || !!keyed}
                class:writable
                class:tentative={o.myStatus === "tentative" || o.showAs === "tentative"}
                class:free={o.showAs === "free"}
                class:cancelled={o.status === "cancelled"}
                class:pending={o.pending && markedKeys.includes(key)}
                style={styleOf(o)}
                style:top="{top}px"
                style:height="{height - 2}px"
                style:left="calc({(p.column / p.columns) * 100}% + 2px)"
                style:width="calc({100 / p.columns}% - 4px)"
                style:transform={dragging && liftOffset ? `translate(${liftOffset.x}px, ${liftOffset.y}px)` : keyed ? `translateX(${(keyed.day - i) * ((columnsEl?.clientWidth ?? 0) / days.length)}px)` : undefined}
                title="{o.title} · {time(o.start)}–{time(o.end)}{o.location ? ` · ${o.location}` : ''}"
                data-key={key}
                onpointerdown={(e) => down(e, o, i)}
                ondblclick={() => onopen(o)}
                oncontextmenu={(e) => menuAt(e, o)}
                onkeydown={(e) => {
                  if (e.key === "Enter") onopen(o);
                  else if (menuKey(e)) menuAt(e, o);
                  else eventKey(e, o, i, null);
                }}
                onfocusout={() => kb?.key === key && commitKb(false)}
              >
                {#if writable && startsHere && height >= 24}
                  <span class="edge top" data-edge="top" onpointerdown={(e) => edge(e, "top", o, i)} aria-hidden="true"></span>
                {/if}
                <span class="title">{#if o.private}<span class="lock" aria-label="Private" title="Private">🔒︎</span>{/if}{o.title || "(No title)"}</span>
                {#if height >= 36}
                  <span class="meta">{resize ? `${time(at(i, resize.start))}–${time(at(i, resize.end))}` : `${time(o.start)}–${time(o.end)}`}{o.location ? ` · ${o.location}` : ""}</span>
                {/if}
                {#if height >= 54}
                  {@const acct = accountOf?.(o)}
                  {#if acct}<span class="meta acct" style={acct.style}><span class="acct-dot" aria-hidden="true"></span>{acct.name}</span>{/if}
                {/if}
                {#if writable && endsHere}
                  <span class="edge bottom" data-edge="bottom" onpointerdown={(e) => edge(e, "bottom", o, i)} aria-hidden="true"></span>
                {/if}
              </button>
              {#if mine && live?.copying}
                <span
                  class="event timed copy-clone lifted"
                  style={styleOf(o)}
                  style:top="{top}px"
                  style:height="{height - 2}px"
                  style:left="calc({(p.column / p.columns) * 100}% + 2px)"
                  style:width="calc({100 / p.columns}% - 4px)"
                  style:transform="translate({live.shiftDays * live.colW}px, {(live.shiftMin / 60) * HOUR}px)"
                  aria-hidden="true"
                  ><span class="title">{o.title || "(No title)"}</span></span
                >
              {/if}
            {/each}
            {#if g?.moved && live?.kind === "create" && live.day === i && !g.outside}
              <div class="newblock" data-new-block style:top="{(live.start / 60) * HOUR}px" style:height="{((live.end - live.start) / 60) * HOUR - 2}px">
                <span class="in ph">New event</span>
                <small>{time(at(i, live.start))} – {time(at(i, live.end))}</small>
              </div>
            {/if}
            {#if quick && !quick.ad && quick.day === i}
              <div class="newblock" data-quick data-new-block style:top="{(quick.start / 60) * HOUR}px" style:height="{((quick.end - quick.start) / 60) * HOUR - 2}px">
                <input
                  class="in"
                  bind:this={quickInput}
                  bind:value={quick.title}
                  placeholder="New event"
                  aria-label="Event title"
                  onkeydown={quickKey}
                />
                <small>{time(at(i, quick.start))} – {time(at(i, quick.end))}</small>
              </div>
            {/if}
            {#if slot && slot.day === i && !quick}
              <span class="slotcur" data-slot style:top="{(slot.start / 60) * HOUR}px" style:height="{((slot.end - slot.start) / 60) * HOUR - 2}px" aria-hidden="true"
                >{#if canCreate && hintFits(slot)}<span class="hint">{slotHint(slot)}</span>{/if}</span
              >
            {/if}
            {#if i === todayIndex}
              <span class="now" style:top="{(minutesInto(now, day) / 60) * HOUR}px" aria-hidden="true"></span>
            {/if}
          </div>
        {/each}
        </div>
        <span class="lines" aria-hidden="true"></span>
        {#if tipText && labelAt}
          <DragTip a={tipText.a} b={tipText.b} left={labelAt.left} top={labelAt.top} flip={labelAt.flip} />
        {/if}
        {#if kbLive && kbTimes}
          {@const colW = (columnsEl?.clientWidth ?? 0) / days.length}
          <DragTip
            a="{dayLabel(kbTimes.start)} · {time(kbTimes.start)} – {time(kbTimes.end)}"
            b="Saved when you stop"
            left={Math.max(0, Math.min(kbLive.day * colW + 8, (columnsEl?.clientWidth ?? 0) - 200))}
            top={(kbLive.end / 60) * HOUR + 4}
          />
        {/if}
        {#if quick && !quick.ad}
          <QuickStrip calendars={quickCalendars} bind:calendarId={quick.calendarId} style="left:{quick.left}px;top:{quick.top}px" onmore={moreOptions} onkeydown={quickKey} />
        {/if}
      </div>
    </div>
  </div>
  {#if g?.moved}
    <!-- The pointer of the drag in progress, over the whole grid: one element changes, not the style of every element under it. -->
    <div
      class="cursor"
      class:g-move={(lv?.kind === "move" || lv?.kind === "admove") && !lv.denied && !lv.copying && !g.outside}
      class:g-copy={lv?.copying && !g.outside}
      class:g-denied={lv?.denied || g.outside}
      class:g-resize={(lv?.kind === "top" || lv?.kind === "bottom") && !g.outside}
      class:g-hresize={(lv?.kind === "adleft" || lv?.kind === "adright") && !g.outside}
      aria-hidden="true"
    ></div>
  {/if}
  {#if slotMenu && slotMenuItems.length > 0}
    <ContextMenu x={slotMenu.x} y={slotMenu.y} label="New event" items={slotMenuItems} onclose={closeSlotMenu} />
  {/if}
  {#if kb}<KeyHint title={kb.o.title} mode={kb.ad ? "allday" : "timed"} />{/if}
  <div class="sr-only" role="status" aria-live="polite" data-key-status>{announced}</div>
</div>

<style>
  .grid {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto auto minmax(0, 1fr);
    height: 100%;
    min-height: 0;
    background: var(--surface);
    --gutter: 64px;
  }
  .head,
  .allday {
    display: grid;
    grid-template-columns: var(--gutter) 1fr;
    border-bottom: 1px solid var(--line);
    /* Clear of the time grid's scroll bar, when it takes room. */
    margin-right: var(--bar, 0px);
  }
  /* Tracks of minmax(0, 1fr): no content, and no positioned label or strip, can widen a column (card ux-115). */
  .allday {
    grid-template-columns: var(--gutter) minmax(0, 1fr);
  }
  .head {
    grid-template-columns: var(--gutter) repeat(var(--days), minmax(0, 1fr));
  }
  .gutter {
    width: var(--gutter);
  }
  .label {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    padding: var(--space-3) var(--space-3) 0;
  }
  .dayhead {
    padding: var(--space-3) var(--space-4);
    border-left: 1px solid var(--line);
    font-size: var(--text-md);
    color: var(--text-secondary);
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
  }
  .dayhead .num {
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .dayhead.today .dow {
    color: var(--accent);
    font-weight: var(--weight-strong);
  }
  .dayhead.today .num {
    background: var(--accent);
    color: var(--accent-text);
    border-radius: var(--radius-full);
    padding: 0 var(--space-3);
  }
  .allday-items {
    display: grid;
    grid-template-columns: repeat(var(--days), minmax(0, 1fr));
    grid-auto-flow: row dense;
    grid-auto-rows: minmax(24px, auto);
    min-height: 30px;
    max-height: 96px;
    overflow: auto;
    background-image: linear-gradient(to right, var(--line) 1px, transparent 1px);
    background-size: calc(100% / var(--days)) 100%;
  }
  .scroll {
    overflow-y: auto;
    min-height: 0;
  }
  .scroll:focus {
    outline: none;
  }
  .scroll:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  /* The cursor over free time, moved with the arrow keys. */
  .slotcur {
    position: absolute;
    left: 2px;
    right: 2px;
    z-index: 4;
    box-sizing: border-box;
    border: 2px solid var(--focus);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--focus) 12%, transparent);
    pointer-events: none;
    overflow: hidden;
    padding: 1px var(--space-3);
  }
  /* The hint inside the selected slot or days (card ux-117). */
  .slotcur .hint,
  .adsel .hint {
    display: block;
    font-size: var(--text-xs);
    line-height: 16px;
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* The days selected in the all-day row: the slot cursor's look, over the row. */
  .adsel {
    position: absolute;
    top: 2px;
    bottom: 2px;
    left: calc(var(--gutter) + (100% - var(--gutter)) * var(--first) / var(--days) + 2px);
    width: calc((100% - var(--gutter)) * var(--span) / var(--days) - 4px);
    z-index: 2;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    padding: 0 var(--space-3);
    border: 2px solid var(--focus);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--focus) 12%, transparent);
    pointer-events: none;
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
  .body {
    display: grid;
    grid-template-columns: var(--gutter) minmax(0, 1fr);
    position: relative;
  }
  .hours {
    position: relative;
  }
  .hour {
    position: absolute;
    right: var(--space-3);
    transform: translateY(-50%);
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  /* The day columns, the hour lines over their off-hours shading, and the drag label and title strip
     placed over them. WebKit widened every column of the grid once an absolutely positioned label
     was a child of it, hiding the column lines (card ux-115), so the label and strip sit in this
     block, outside the grid. */
  .columns {
    position: relative;
    /* The grid area, stated: WebKit sized this grid item from its positioned children, as it did the
       first day column (below), and left it as wide as the whole grid and no taller than nothing. */
    width: 100%;
    height: 100%;
    user-select: none;
    -webkit-user-select: none;
  }
  .days {
    display: grid;
    grid-template-columns: repeat(var(--days), minmax(0, 1fr));
    height: 100%;
  }
  .column {
    position: relative;
    /* WebKit stretched the first column holding a timed event to the width
       of the whole grid on the first layout (an explicit width resolves
       against the grid area, so it cannot). */
    width: 100%;
    border-left: 1px solid var(--line);
  }
  .off {
    position: absolute;
    left: 0;
    right: 0;
    background: var(--off-hours);
    pointer-events: none;
  }
  /* The hour lines of every day in one layer, above the off-hours shading and under the events. */
  .lines {
    position: absolute;
    inset: 0;
    background-image: repeating-linear-gradient(to bottom, var(--line) 0 1px, transparent 1px var(--hour));
    pointer-events: none;
  }
  .event {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0;
    text-align: left;
    min-width: 0;
    overflow: hidden;
    padding: var(--space-1) var(--space-3);
    background: var(--c-soft);
    color: var(--c-text);
    border: 0;
    border-left: 3px solid var(--c);
    border-radius: calc(var(--radius-sm) + 1px);
    box-shadow: none;
    font-size: var(--text-sm);
    line-height: 1.3;
    height: auto;
    cursor: default;
    /* No fade from the app's button style: an event's background never changes, and a drag should repaint nothing it does not move. */
    transition: none;
  }
  .event:hover:not(:disabled) {
    background: var(--c-soft);
    filter: brightness(0.97);
  }
  .event.free {
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--c);
  }
  .acct {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .acct-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--acct);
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
  .event.cancelled .title {
    text-decoration: line-through;
  }
  .event.pending {
    border-left-style: dashed;
  }
  .event.selected {
    outline: 2px solid var(--c);
    outline-offset: 0;
    box-shadow: var(--shadow-2);
    z-index: 2;
  }
  .event .title {
    font-weight: var(--weight-strong);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
  }
  .event .meta {
    font-size: var(--text-xs);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
  }
  .timed {
    position: absolute;
    z-index: 1;
    touch-action: none;
  }
  .timed.writable {
    cursor: move;
  }
  /* The block being moved or resized: lifted, with a 2 px outline in its calendar's colour. */
  .timed.lifted {
    z-index: 5;
    box-shadow: 0 0 0 2px var(--c), var(--shadow-2);
  }
  .timed.dragging {
    opacity: 0.92;
  }
  /* Where the event was: dashed, in the calendar's colour. */
  .ghost {
    position: absolute;
    z-index: 2;
    box-sizing: border-box;
    border: 1.5px dashed var(--c);
    border-radius: calc(var(--radius-sm) + 1px);
    background: color-mix(in srgb, var(--c) 7%, transparent);
    pointer-events: none;
  }
  .endline {
    position: absolute;
    z-index: 6;
    height: 0;
    border-top: 1.5px dashed var(--c);
    pointer-events: none;
  }
  .copy-clone {
    pointer-events: none;
    opacity: 0.92;
  }
  /* The top and bottom edges: a 6 px grab area; the 28 x 4 px handle shows on hover and while the event is dragged or resized, not for a mere selection. */
  .edge {
    position: absolute;
    left: 0;
    right: 0;
    height: 6px;
    cursor: ns-resize;
    z-index: 1;
  }
  .edge.top {
    top: 0;
  }
  .edge.bottom {
    bottom: 0;
  }
  .edge::after {
    content: "";
    position: absolute;
    left: 50%;
    width: 28px;
    height: 4px;
    margin-left: -14px;
    border-radius: 2px;
    background: var(--c);
    box-shadow: 0 0 0 1.5px var(--surface);
    opacity: 0;
  }
  .edge.top::after {
    top: -1px;
  }
  .edge.bottom::after {
    bottom: -1px;
  }
  .event:hover .edge::after,
  .event.lifted .edge::after {
    opacity: 1;
  }
  /* The block made by dragging on empty time, then holding the title field. */
  .newblock {
    position: absolute;
    left: 2px;
    right: 2px;
    z-index: 6;
    box-sizing: border-box;
    overflow: hidden;
    padding: var(--space-1) var(--space-3);
    border-radius: calc(var(--radius-sm) + 1px);
    background: var(--accent-soft);
    color: var(--text);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    font-size: var(--text-sm);
  }
  .newblock .in {
    display: block;
    width: 100%;
    min-height: 20px;
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-weight: var(--weight-strong);
    box-shadow: none;
  }
  .newblock .in.ph,
  .newblock .in::placeholder {
    color: var(--text-tertiary);
    font-weight: 500;
  }
  .newblock small {
    display: block;
    font-size: var(--text-xs);
    color: var(--text-secondary);
    font-variant-numeric: tabular-nums;
  }
  /* The two times being chosen, in the hour gutter. */
  .mark {
    position: absolute;
    right: 0;
    transform: translateY(-50%);
    padding: 0 var(--space-3);
    background: var(--surface);
    color: var(--accent);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    z-index: 7;
  }
  .column.creatable {
    cursor: default;
  }
  /* Over the whole grid while a drag is going on, so the pointer is the drag's wherever it is. */
  .cursor {
    position: absolute;
    inset: 0;
    z-index: 20;
  }
  .g-move {
    cursor: move;
  }
  .g-copy {
    cursor: copy;
  }
  .g-denied {
    cursor: not-allowed;
  }
  .g-resize {
    cursor: ns-resize;
  }
  .g-hresize {
    cursor: ew-resize;
  }
  .allday {
    position: relative;
  }
  .allday-event {
    position: relative;
    margin: 2px;
    justify-content: center;
    min-height: 22px;
    touch-action: none;
  }
  .allday-event.writable {
    cursor: move;
  }
  .allday-event.lifted {
    z-index: 5;
    box-shadow: 0 0 0 2px var(--c), var(--shadow-2);
    opacity: 0.92;
  }
  /* Where the bar was: dashed, in the calendar's colour. */
  .ad-ghost {
    margin: 2px;
    box-sizing: border-box;
    min-height: 22px;
    border: 1.5px dashed var(--c);
    border-radius: calc(var(--radius-sm) + 1px);
    background: color-mix(in srgb, var(--c) 7%, transparent);
    pointer-events: none;
  }
  /* The bar made by dragging on the row, then holding the title field. */
  .adnew {
    margin: 2px;
    box-sizing: border-box;
    min-height: 22px;
    display: flex;
    align-items: center;
    padding: 0 var(--space-3);
    border-radius: calc(var(--radius-sm) + 1px);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    font-size: var(--text-sm);
    color: var(--text);
    z-index: 3;
  }
  .adnew .in {
    width: 100%;
    min-height: 20px;
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-weight: var(--weight-strong);
    box-shadow: none;
  }
  .adnew .in.ph,
  .adnew .in::placeholder {
    color: var(--text-tertiary);
    font-weight: 500;
  }
  /* The left and right edges of an all-day bar: a 6 px grab area; the 4 x 14 px handle shows on hover and while the bar is dragged or resized, not for a mere selection. */
  .hdl {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 6px;
    cursor: ew-resize;
    z-index: 1;
  }
  .hdl.l {
    left: 0;
  }
  .hdl.r {
    right: 0;
  }
  .hdl::after {
    content: "";
    position: absolute;
    top: 50%;
    width: 4px;
    height: 14px;
    margin-top: -7px;
    border-radius: 2px;
    background: var(--c);
    box-shadow: 0 0 0 1.5px var(--surface);
    opacity: 0;
  }
  .hdl.l::after {
    left: -1px;
  }
  .hdl.r::after {
    right: -1px;
  }
  .allday-event:hover .hdl::after,
  .allday-event.lifted .hdl::after {
    opacity: 1;
  }
  .now {
    position: absolute;
    left: -4px;
    right: 0;
    height: 2px;
    background: var(--danger);
    z-index: 4;
    pointer-events: none;
  }
  .now::before {
    content: "";
    position: absolute;
    left: 0;
    top: -3px;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--danger);
  }
</style>
