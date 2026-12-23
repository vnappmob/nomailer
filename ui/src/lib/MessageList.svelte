<script lang="ts">
  import { untrack, type Snippet } from "svelte";
  import { safeImageSrc } from "./safeImage";
  import type { CategoryDef, EmailRow } from "../bridge";
  import { categoryStyle, shownAll } from "./categories";
  import { dueText } from "./followup";
  import { snoozedText } from "./snooze";
  import Icon from "./Icon.svelte";
  import { initials, longDate, senderTint, shortDate } from "./format";
  import { hoveredRow } from "./listHover";
  import { layout, visibleRange } from "./listLayout";
  import Marked from "./Marked.svelte";
  import { startsRowDrag } from "./rowDrag";
  import { autoScrollSpeed, rangeEndAt, type DragKeys } from "./dragSelect";
  import { followsSelected, runEdge } from "./selectionRuns";
  import { personLine, type ListContext } from "./rowPerson";

  /** Rows rendered above and below the visible ones, so fast scrolling shows no blanks. */
  const OVERSCAN = 8;
  /** Older rows are requested when the window comes this close to the last loaded row. */
  const NEAR_END = 40;

  let {
    rows,
    showCount = false,
    rowHeight = 56,
    senderImages = true,
    highlight = [],
    dateGroups = true,
    selectedId,
    selectedIds = [],
    canArchive = false,
    hasMore,
    loading,
    resetKey,
    onopen,
    onmore,
    oncontext,
    onrowdrag,
    dragging = false,
    liveIds = null,
    onselectdrag,
    onwindow,
    ondragout,
    onquick,
    categories = [],
    photos = {},
    context = { role: null, search: false },
    accountOf,
    footer,
  }: {
    /**
     * The account of a row in a unified view, with its colour as an inline
     * style (`--acct`), for the bar at the row's edge and the name under the
     * time (card ux-38, D50); null or absent outside one.
     */
    accountOf?: ((row: EmailRow) => { name: string; style: string } | null) | null;
    /** Shown after the last row, inside the scrolling list (the backfill's progress row, D49). */
    footer?: Snippet;
    /**
     * The folder the rows come from (its role), or search results across
     * folders: Sent and Drafts name the recipients instead of the sender (card ux-15).
     */
    context?: ListContext;
    /** Contact photos by lower-case sender address, as `data:` URIs (card p4-22). */
    photos?: Record<string, string>;
    /** The account's master list of categories, for their names and colours (card p4-23). */
    categories?: CategoryDef[];
    rows: EmailRow[];
    /** Rows are conversations: show the number of messages. */
    showCount?: boolean;
    /**
     * Height of every row in pixels, set by the density. All rows have the
     * same height, so the visible window is plain arithmetic.
     */
    rowHeight?: number;
    /** The sender's initials in a tinted circle (D28). */
    senderImages?: boolean;
    /** Words of the search the rows answer, marked in the sender, subject and preview. */
    highlight?: string[];
    /** Day-group headers ("Today", "Yesterday") when the rows are in date order. */
    dateGroups?: boolean;
    selectedId: number | null;
    /** Rows in a multiple selection (two or more); they are highlighted like the open row. */
    selectedIds?: number[];
    /** The quick-action bar offers Archive. */
    canArchive?: boolean;
    /** More rows may exist beyond the loaded ones. */
    hasMore: boolean;
    loading: boolean;
    /** The list starts at the top again when this changes (another folder, a search). */
    resetKey: unknown;
    onopen: (row: EmailRow, keys: { toggle: boolean; shift: boolean }) => void;
    /** A quick-action button on a row was pressed. */
    onquick: (row: EmailRow, action: "delete" | "archive" | "flag" | "read") => void;
    onmore: () => void;
    /** The row was right-clicked at these window coordinates. */
    oncontext: (row: EmailRow, x: number, y: number) => void;
    /**
     * The main button was pressed on the row; the parent tracks a drag from
     * here (`trackRowDrag`), passing `vertical` on as its hook so that a press
     * that moves mostly vertically selects a range instead (card ux-109).
     */
    onrowdrag: (row: EmailRow, e: PointerEvent, vertical?: (move: PointerEvent | MouseEvent) => void) => void;
    /**
     * The rows of a press-and-drag selection in progress (card ux-109), shown
     * selected instead of the selection; null when no range is dragged.
     */
    liveIds?: number[] | null;
    /**
     * Press and drag to select (card ux-109): the range started on a row, its
     * end moved to another row, the button was released, or Escape (or a
     * cancelled pointer) dropped it. `row` is the pressed row at the start,
     * else the row the range ends on.
     */
    onselectdrag?: (e: { phase: "start"; row: number; keys: DragKeys } | { phase: "move" | "end" | "cancel"; row: number }) => void;
    /** Rows are being dragged onto a folder: no row shows hover meanwhile (card ux-108). */
    dragging?: boolean;
    /** Double-click or Enter: the message in a window of its own (card p4-20). */
    onwindow?: (row: EmailRow) => void;
    /** Dragging with Option or Alt held: the message goes out of the window as a file (desktop only). */
    ondragout?: (row: EmailRow) => void;
  } = $props();

  const multi = $derived(new Set(selectedIds));
  /**
   * The rows drawn selected: a range being dragged, the multiple selection,
   * else the open row. Contiguous ones form one block (card ux-109).
   */
  const shownSelected = $derived(
    liveIds !== null ? new Set(liveIds) : multi.size >= 2 ? multi : new Set(selectedId !== null ? [selectedId] : []),
  );
  const isShownSelected = (row: EmailRow) => shownSelected.has(row.id);
  /** A press-and-drag selection is being made: hover and quick actions pause. */
  let selecting = $state(false);
  /** Read once by screen readers when a dragged range is released with two rows or more. */
  let announce = $state("");
  /** The one row in the Tab order (a roving tab stop): the open row, else the first. WebKit
   * on macOS leaves buttons out of the Tab order unless they set a tabindex (ux-01). */
  const focusId = $derived(rows.some((r) => r.id === selectedId) ? selectedId : (rows[0]?.id ?? null));

  let viewport = $state<HTMLDivElement | null>(null);
  let scrollTop = $state(0);
  /**
   * True from a list key until the pointer really moves: the row under a
   * resting pointer stayed hovered while the arrow keys moved the selection,
   * which looked like a second selected row. Hover pauses meanwhile.
   */
  let keyed = $state(false);
  /** The pointer in window coordinates; null when it left the window or a native drag took it. */
  let pointerAt: { x: number; y: number } | null = null;
  /** The topmost element under the pointer was in the list when it last moved. */
  let pointerOver = false;
  /**
   * The row shown hovered (card ux-108). Not `:hover`: WebKit updates that
   * only when the mouse moves, and in the desktop app it stayed on rows the
   * pointer had left (`lib/listHover.ts`). It is worked out again whenever
   * the pointer moves, the list scrolls, its rows change, a drag ends or a
   * list key is pressed, and cleared when the pointer leaves the window.
   */
  let hoverId = $state<number | null>(null);

  function rehover() {
    if (!viewport) {
      hoverId = null;
      return;
    }
    const box = viewport.getBoundingClientRect();
    hoverId =
      hoveredRow({
        pointer: pointerAt,
        over: pointerOver,
        box: { left: box.left, top: box.top, right: box.left + viewport.clientWidth, bottom: box.top + viewport.clientHeight },
        scrollTop: viewport.scrollTop,
        items: placed.items,
        paused: keyed || dragging || selecting,
      })?.id ?? null;
  }

  /** The pointer is somewhere else than the list knows: no row is hovered until it moves again. */
  function pointerGone() {
    pointerAt = null;
    pointerOver = false;
    hoverId = null;
  }
  const LIST_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"]);
  let height = $state(0);

  /** The day of the layout: groups are recomputed when the rows change, which a sync does at least every few minutes. */
  const placed = $derived(layout(rows, (r) => r.receivedAt, rowHeight, dateGroups, new Date()));
  const range = $derived(visibleRange(placed.items, scrollTop, height, OVERSCAN));
  const visible = $derived(placed.items.slice(range[0], range[1]));
  /** Index of the last rendered row, for asking for older rows. */
  const last = $derived.by(() => {
    for (let i = range[1] - 1; i >= range[0]; i--) {
      const item = placed.items[i];
      if (item?.kind === "row") return item.index + 1;
    }
    return 0;
  });

  $effect(() => {
    void resetKey;
    if (viewport) viewport.scrollTop = 0;
    scrollTop = 0;
  });

  $effect(() => {
    if (hasMore && !loading && last >= rows.length - NEAR_END) onmore();
  });

  // Rows that change under a resting pointer (a delete, a sync) and the end of a drag move the hover.
  $effect(() => {
    void placed;
    void dragging;
    untrack(rehover);
  });

  /** How many rows fit in the list: the step of Shift+Page Up and Page Down (card ux-109). */
  export function pageRows(): number {
    return Math.max(1, Math.floor((viewport?.clientHeight ?? 0) / rowHeight));
  }

  /**
   * Press and drag to select (card ux-109), from the first move past the
   * threshold that was mostly vertical. The range runs from the pressed row
   * to the row under the pointer (headers excluded), the list scrolls in a
   * band at its top and bottom edges, Escape drops the range, and the click
   * that follows the release is swallowed. The parent keeps the selection.
   */
  function selectDrag(row: EmailRow, press: PointerEvent | MouseEvent, first: PointerEvent | MouseEvent) {
    const vp = viewport;
    if (!vp || !onselectdrag) return;
    const report = onselectdrag;
    const anchorIndex = rows.findIndex((r) => r.id === row.id);
    selecting = true;
    hoverId = null;
    announce = "";
    report({ phase: "start", row: row.id, keys: { toggle: press.metaKey || press.ctrlKey, shift: press.shiftKey } });
    let y = first.clientY;
    let end = row.id;
    const update = () => {
      const box = vp.getBoundingClientRect();
      const at = rangeEndAt(placed.items, y - box.top + vp.scrollTop, anchorIndex);
      if (at && at.id !== end) {
        end = at.id;
        report({ phase: "move", row: end });
      }
    };
    let frame = 0;
    const scroll = () => {
      const box = vp.getBoundingClientRect();
      const by = autoScrollSpeed(y, box.top, box.top + vp.clientHeight);
      if (by !== 0) {
        const before = vp.scrollTop;
        vp.scrollTop += by;
        if (vp.scrollTop !== before) {
          scrollTop = vp.scrollTop;
          update();
        }
      }
      frame = requestAnimationFrame(scroll);
    };
    const move = (e: PointerEvent) => {
      e.preventDefault();
      y = e.clientY;
      update();
    };
    const finish = (phase: "end" | "cancel") => {
      document.removeEventListener("pointermove", move, true);
      document.removeEventListener("pointerup", up, true);
      document.removeEventListener("pointercancel", cancel, true);
      document.removeEventListener("keydown", key, true);
      cancelAnimationFrame(frame);
      selecting = false;
      // The release ends in a click on the row or a common ancestor; it must not select a row again.
      const swallow = (c: Event) => {
        c.stopPropagation();
        c.preventDefault();
      };
      document.addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => document.removeEventListener("click", swallow, true), 0);
      const n = liveIds?.length ?? 0;
      report({ phase, row: end });
      if (phase === "end" && n >= 2) announce = `${n} messages selected`;
      rehover();
    };
    const up = () => finish("end");
    const cancel = () => finish("cancel");
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      finish("cancel");
    };
    document.addEventListener("pointermove", move, true);
    document.addEventListener("pointerup", up, true);
    document.addEventListener("pointercancel", cancel, true);
    document.addEventListener("keydown", key, true);
    update();
    frame = requestAnimationFrame(scroll);
  }

  /** Scrolls the row with this id into view, if it is not already. */
  export function reveal(id: number) {
    const i = rows.findIndex((r) => r.id === id);
    if (i < 0 || !viewport) return;
    const top = placed.rowTop[i] ?? 0;
    const bottom = top + rowHeight;
    if (top < viewport.scrollTop) viewport.scrollTop = top;
    else if (bottom > viewport.scrollTop + viewport.clientHeight) viewport.scrollTop = bottom - viewport.clientHeight;
    scrollTop = viewport.scrollTop;
  }
</script>

<svelte:window
  onkeydown={(e) => {
    const t = e.target as HTMLElement | null;
    const typing = t?.closest?.("input, textarea, select, [contenteditable]:not([contenteditable='false'])");
    if (LIST_KEYS.has(e.key) && !typing) {
      keyed = true;
      hoverId = null;
    }
  }}
  onpointermove={(e) => {
    // WebKit can report a move when content scrolls under a resting pointer;
    // only a change of position counts.
    const moved = pointerAt === null || pointerAt.x !== e.clientX || pointerAt.y !== e.clientY;
    pointerAt = { x: e.clientX, y: e.clientY };
    if (moved) keyed = false;
    // The element really under the pointer, not the event's target: a pressed
    // pointer keeps targeting the row it was pressed on. The drag ghost takes
    // no pointer events, so it is never the one found.
    const top = document.elementFromPoint(e.clientX, e.clientY);
    pointerOver = top !== null && viewport !== null && viewport.contains(top);
    rehover();
  }}
  onpointerup={(e) => {
    pointerAt = { x: e.clientX, y: e.clientY };
    rehover();
  }}
  onmouseout={(e) => {
    // To no element: the pointer left the window.
    if (e.relatedTarget === null) pointerGone();
  }}
  onblur={pointerGone}
/>

<div
  class="viewport"
  bind:this={viewport}
  bind:clientHeight={height}
  onscroll={() => {
    if (!viewport) return;
    scrollTop = viewport.scrollTop;
    rehover();
  }}
>
  <ul style:height="{placed.height}px" class:images={senderImages}>
    {#each visible as item, k (item.kind === "row" ? item.row.id : `h:${item.label}`)}
      {#if item.kind === "header"}
        <li class="group" role="presentation" style:top="{item.top}px" style:height="{item.height}px">{item.label}</li>
      {:else}
        {@const row = item.row}
        {@const line = personLine(row, context)}
        {@const sender = line.person}
        {@const tags = shownAll(row.categories, categories)}
        {@const due = row.flagged && row.due ? dueText(row.due, new Date()) : null}
        {@const snoozed = row.snoozedUntil != null ? snoozedText(row.snoozedUntil, new Date()) : null}
        {@const acct = accountOf?.(row) ?? null}
        {@const edge = runEdge(placed.items, range[0] + k, isShownSelected)}
        <li class:hovered={row.id === hoverId} style:top="{item.top}px" style:height="{item.height}px" aria-setsize={rows.length} aria-posinset={item.index + 1}>
          <button
            id="row-{row.id}"
            class="row"
            tabindex={row.id === focusId ? 0 : -1}
            class:hovered={row.id === hoverId}
            class:active={liveIds === null && row.id === selectedId && multi.size < 2}
            class:multi={liveIds !== null ? shownSelected.has(row.id) : multi.has(row.id)}
            class:run-start={edge?.start}
            class:run-end={edge?.end}
            class:after-sel={followsSelected(placed.items, range[0] + k, isShownSelected)}
            class:after-hover={hoverId !== null && !shownSelected.has(hoverId) && followsSelected(placed.items, range[0] + k, (r) => r.id === hoverId)}
            aria-pressed={multi.size > 1 ? multi.has(row.id) : undefined}
            class:unread={row.unread || (row.unreadCount ?? 0) > 0}
            class:in-view={acct !== null}
            style={acct?.style}
            title={acct?.name}
            draggable="true"
            onpointerdown={(e) => {
              // Option or Alt keeps the native drag (the message as files). Any other
              // press is tracked from pointer events (lib/rowDrag.ts), so no native
              // drag session starts and the shell's drop handler cannot take it.
              const el = e.currentTarget;
              el.draggable = e.altKey && ondragout !== undefined;
              if (!startsRowDrag(e)) return;
              // Touch: a vertical swipe scrolls the list; no range is dragged (card ux-109).
              const press = e;
              onrowdrag(row, e, e.pointerType === "touch" || !onselectdrag ? undefined : (m) => selectDrag(row, press, m));
              document.addEventListener("pointerup", () => (el.draggable = true), { once: true, capture: true });
              document.addEventListener("pointercancel", () => (el.draggable = true), { once: true, capture: true });
            }}
            onclick={(e) => onopen(row, { toggle: e.metaKey || e.ctrlKey, shift: e.shiftKey })}
            ondblclick={() => onwindow?.(row)}
            onkeydown={(e) => {
              if (e.key === "Enter" && onwindow && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) {
                // The button's own Enter would click, which only selects.
                e.preventDefault();
                onwindow(row);
              }
            }}
            oncontextmenu={(e) => {
              e.preventDefault();
              oncontext(row, e.clientX, e.clientY);
            }}
            ondragstart={(e) => {
              if (!e.altKey || !ondragout) return;
              // Out of the window as files: the shell starts the drag. Pointer
              // events stop meanwhile, so the list no longer knows where it is.
              e.preventDefault();
              pointerGone();
              ondragout(row);
            }}
            ondragend={pointerGone}
          >
            {#if senderImages}
              {@const photo = sender ? photos[sender.email.toLowerCase()] : undefined}
              {#if photo}
                <img class="avatar photo" src={safeImageSrc(photo)} alt="" aria-hidden="true" />
              {:else}
                <span class="avatar tint-{sender ? senderTint(sender) : 1}" aria-hidden="true">{sender ? initials(sender) : "?"}</span>
              {/if}
            {/if}
            <span class="mark" aria-hidden="true"></span>
            {#if acct}<span class="acct-bar" aria-hidden="true"></span>{/if}
            <span class="body">
              <span class="line">
                <span class="from">{#if line.draft}<span class="draft">Draft</span>{" "}{/if}<Marked text={line.text} words={highlight} /></span>
                {#if showCount && (row.count ?? 1) > 1}<span class="n" title="{row.count} messages{(row.unreadCount ?? 0) > 0 ? `, ${row.unreadCount} unread` : ''}">{row.count}</span>{/if}
                <span class="date" title={longDate(row.receivedAt)}>{#if tags.length > 0}<span class="dots" title={tags.map((t) => t.name).join(", ")} aria-label="Categories: {tags.map((t) => t.name).join(', ')}">{#each tags.slice(0, 3) as t (t.name)}<span class="dot" style={categoryStyle(t.colour)}></span>{/each}</span>{/if}{#if row.pinned}<span class="state pin" role="img" title="Pinned" aria-label="Pinned"><Icon name="pin" size={12} /></span>{/if}{#if snoozed}<span class="snoozed" title="Snoozed">{snoozed}</span>{/if}{#if row.muted}<span class="state" title="Muted" aria-label="Muted"><Icon name="bellOff" size={12} /></span>{/if}{#if row.answered}<span class="state" title="Replied" aria-label="Replied"><Icon name="reply" size={12} /></span>{:else if row.forwarded}<span class="state" title="Forwarded" aria-label="Forwarded"><Icon name="forward" size={12} /></span>{/if}{#if row.flagged}<span class="flag" title="Flagged"><Icon name="flag" size={12} /></span>{#if due}<span class="due" class:overdue={due.overdue}>{due.text}</span>{/if}{:else if row.complete}<span class="done" title="Follow-up complete" aria-label="Follow-up complete"><Icon name="check" size={12} /></span>{/if}{#if row.importance === "high"}<span class="importance high" role="img" title="High importance" aria-label="High importance"><Icon name="importanceHigh" size={12} /></span>{:else if row.importance === "low"}<span class="importance low" role="img" title="Low importance" aria-label="Low importance"><Icon name="importanceLow" size={12} /></span>{/if}{#if row.hasAttachment}<span class="clip" role="img" title="Has attachments" aria-label="Has attachments"><Icon name="attach" size={12} /></span>{/if}{shortDate(row.receivedAt)}</span>
              </span>
              <span class="second" class:with-acct={acct !== null}>
                <span class="subject"><Marked text={row.subject ?? "(no subject)"} words={highlight} /></span>
                {#if acct}<span class="acct"><span class="acct-dot" aria-hidden="true"></span><span class="sr">Account: </span>{acct.name}</span>{/if}
                <span class="preview"><Marked text={row.preview ?? ""} words={highlight} /></span>
              </span>
            </span>
          </button>
          {#if multi.size < 2 && liveIds === null}
          <span class="quick" role="toolbar" aria-label="Quick actions">
            <button type="button" tabindex="-1" title="Delete" aria-label="Delete" onclick={() => onquick(row, "delete")}><Icon name="trash" size={14} /></button>
            {#if canArchive}
              <button type="button" tabindex="-1" title="Archive" aria-label="Archive" onclick={() => onquick(row, "archive")}><Icon name="archive" size={14} /></button>
            {/if}
            <button
              type="button"
              tabindex="-1"
              class:on={row.flagged}
              title={row.flagged ? "Clear flag" : "Flag"}
              aria-label={row.flagged ? "Clear flag" : "Flag"}
              aria-pressed={row.flagged}
              onclick={() => onquick(row, "flag")}><Icon name="flag" size={14} /></button
            >
            <button
              type="button"
              tabindex="-1"
              title={row.unread || (row.unreadCount ?? 0) > 0 ? "Mark as read" : "Mark as unread"}
              aria-label={row.unread || (row.unreadCount ?? 0) > 0 ? "Mark as read" : "Mark as unread"}
              onclick={() => onquick(row, "read")}
              ><Icon name={row.unread || (row.unreadCount ?? 0) > 0 ? "read" : "unread"} size={14} /></button
            >
          </span>
          {/if}
        </li>
      {/if}
    {/each}
  </ul>
  {@render footer?.()}
  <span class="sr" role="status" aria-live="polite">{announce}</span>
</div>

<style>
  .viewport {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    position: relative;
  }
  li {
    position: absolute;
    left: 0;
    right: 0;
    padding: 0 var(--space-2);
  }
  .group {
    display: flex;
    align-items: flex-end;
    padding: 0 var(--space-5) var(--space-2);
    box-sizing: border-box;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .row {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-items: center;
    gap: var(--space-3);
    box-sizing: border-box;
    width: 100%;
    height: 100%;
    padding: 0 var(--space-3) 0 var(--space-5);
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
    font-size: var(--text-md);
    text-align: left;
    overflow: hidden;
  }
  /* A hairline between rows, hidden next to the hovered and selected row. */
  li:not(.group) + li:not(.group) .row::before {
    content: "";
    position: absolute;
    top: 0;
    left: var(--space-5);
    right: var(--space-3);
    border-top: 1px solid var(--line);
  }
  /* The hovered row is tracked by the list (card ux-108), not by `:hover`. */
  .row.hovered {
    background: var(--surface-hover);
  }
  .row.active,
  .row.multi {
    background: var(--surface-selected);
  }
  /* The hairline's states. Each selector repeats the one that draws the
     hairline, so it wins: the hairline is hidden above and below the hovered
     row and the open row and at the edges of a selected block, and drawn in
     --line-selected inside a block (card ux-109), also on a hovered row. */
  li:not(.group) + li:not(.group) .row.hovered::before,
  li:not(.group) + li:not(.group) .row.active::before,
  li:not(.group) + li:not(.group) .row.multi.run-start::before,
  li:not(.group) + li:not(.group) .row.after-sel::before,
  li:not(.group) + li:not(.group) .row.after-hover::before {
    border-color: transparent;
  }
  li:not(.group) + li:not(.group) .row.multi:not(.run-start)::before {
    border-color: var(--line-selected);
  }
  /* A multiple selection (card ux-109, option C): contiguous selected rows are
     one block, rounded only at its first and last row, with the hairline in
     --line-selected inside it; the hairline below a block is hidden. Hovering
     a selected row darkens it and keeps the hairlines. */
  .row.multi {
    border-radius: 0;
  }
  .row.multi.run-start {
    border-top-left-radius: var(--radius-md);
    border-top-right-radius: var(--radius-md);
  }
  .row.multi.run-end {
    border-bottom-left-radius: var(--radius-md);
    border-bottom-right-radius: var(--radius-md);
  }
  .row.multi.hovered {
    background: var(--surface-pressed);
  }
  /* Quick actions: over the right end of the first line while the pointer is on the row (D28 mockup).
     Not for focus: a clicked row keeps it, and its bar stayed after the pointer left (card ux-137). */
  .quick {
    position: absolute;
    top: var(--space-2);
    right: var(--space-4);
    display: none;
    gap: 1px;
    padding: 2px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    box-shadow: var(--shadow-1);
  }
  li.hovered .quick {
    display: flex;
  }
  .quick button {
    display: inline-grid;
    place-items: center;
    width: 26px;
    min-height: 26px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .quick button:hover {
    background: var(--surface-hover);
    color: var(--text);
  }
  .quick button.on {
    color: var(--flag);
  }
  /* The frame of the focused row is a pseudo-element drawn after the hairline
     (::before), so the hairline never cuts it; an outline would be painted
     under the positioned hairline. */
  .row:focus-visible {
    outline: none;
  }
  .row:focus-visible::after {
    content: "";
    position: absolute;
    inset: 0;
    box-sizing: border-box;
    border: 2px solid var(--focus);
    /* Always rounded, also in the middle of a selected block (card ux-109). */
    border-radius: var(--radius-md);
    pointer-events: none;
    z-index: 1;
  }
  .mark {
    position: absolute;
    left: 7px;
    /* Centred on the first line: half a line above the middle of the row. */
    top: 50%;
    width: 6px;
    height: 6px;
    margin-top: -13px;
    border-radius: var(--radius-full);
  }
  .row.unread .mark {
    background: var(--accent);
  }
  .body {
    display: grid;
    gap: var(--space-1);
    min-width: 0;
  }
  .line,
  .second {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
  }
  .from {
    flex: 0 1 auto;
    color: var(--text);
  }
  .from,
  .subject,
  .preview {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row.unread .from,
  .row.unread .subject {
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .n {
    flex-shrink: 0;
    padding: 0 5px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-full);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    line-height: 14px;
  }
  .date {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    margin-left: auto;
    flex-shrink: 0;
    padding-left: var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
  }
  .flag {
    display: inline-flex;
    color: var(--flag);
  }
  /* Importance (card ux-21): a red exclamation mark for High, a quiet down arrow for Low. */
  .importance {
    display: inline-flex;
  }
  .importance.high {
    color: var(--danger);
  }
  .importance.low {
    color: var(--text-tertiary);
  }
  /* A file attached (card ux-18). */
  .clip {
    display: inline-flex;
    color: var(--text-tertiary);
  }
  /* Outlook's red "[Draft]" (card ux-15). */
  .draft {
    color: var(--danger);
    font-weight: var(--weight-strong);
  }
  /* Categories (card p4-23): up to three dots before the date. */
  .dots {
    display: inline-flex;
    gap: 2px;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--c);
  }
  .due {
    color: var(--text-secondary);
  }
  /* Card ux-56: the time a snoozed row comes back, and the pin mark in the accent colour. */
  .snoozed {
    color: var(--text-secondary);
  }
  .state.pin {
    color: var(--accent);
  }
  .due.overdue {
    color: var(--danger);
  }
  .done {
    display: inline-flex;
    color: var(--text-tertiary);
  }
  /* Replied or forwarded (card p4-19). */
  .state {
    display: inline-flex;
    color: var(--text-tertiary);
  }
  /* Compact: subject and preview share the second line. */
  .subject {
    flex: 0 1 auto;
  }
  .preview {
    flex: 1 1 0;
    color: var(--text-tertiary);
  }
  .preview::before {
    content: "— ";
  }
  .preview:empty {
    display: none;
  }
  /* Comfortable: the preview gets a third line of its own. */
  :global(:root[data-density="comfortable"]) .second {
    display: grid;
    gap: var(--space-1);
  }
  :global(:root[data-density="comfortable"]) .mark {
    margin-top: -22px;
  }
  /* A unified view (card ux-38, D50): the account's colour as a bar at the
     row's edge; the name under the time in the comfortable density, in the
     row's tooltip in the compact one. */
  .acct-bar {
    position: absolute;
    left: 0;
    top: var(--space-2);
    bottom: var(--space-2);
    width: 3px;
    border-radius: 2px;
    background: var(--acct, var(--text-tertiary));
  }
  .acct {
    display: none;
  }
  :global(:root[data-density="comfortable"]) .second.with-acct {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  :global(:root[data-density="comfortable"]) .with-acct .preview {
    grid-column: 1 / -1;
  }
  :global(:root[data-density="comfortable"]) .acct {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    max-width: 10rem;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }
  .acct-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--acct, var(--text-tertiary));
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  /* Sender images: the circle takes the left column and carries the unread dot at its top right. */
  .images .row {
    grid-template-columns: var(--avatar) minmax(0, 1fr);
    padding-left: var(--space-3);
  }
  .images li:not(.group) + li:not(.group) .row::before {
    left: calc(var(--space-3) + var(--avatar) + var(--space-3));
  }
  .avatar {
    display: grid;
    place-items: center;
    width: var(--avatar);
    height: var(--avatar);
    border-radius: var(--radius-full);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.02em;
  }
  .avatar.photo {
    object-fit: cover;
  }
  .tint-1 {
    background: var(--cal-1-soft);
    color: var(--cal-1-text);
  }
  .tint-2 {
    background: var(--cal-2-soft);
    color: var(--cal-2-text);
  }
  .tint-3 {
    background: var(--cal-3-soft);
    color: var(--cal-3-text);
  }
  .tint-4 {
    background: var(--cal-4-soft);
    color: var(--cal-4-text);
  }
  .images .mark,
  :global(:root[data-density="comfortable"]) .images .mark {
    left: calc(var(--space-3) + var(--avatar) - 7px);
    top: 50%;
    width: 8px;
    height: 8px;
    margin-top: calc(var(--avatar) / -2 - 1px);
    box-shadow: 0 0 0 2px var(--surface);
  }
  .images .row.hovered .mark {
    box-shadow: 0 0 0 2px var(--surface-hover);
  }
  .images .row.active .mark,
  .images .row.multi .mark {
    box-shadow: 0 0 0 2px var(--surface-selected);
  }
  .images .row.multi.hovered .mark {
    box-shadow: 0 0 0 2px var(--surface-pressed);
  }
  :global(:root[data-density="comfortable"]) .preview {
    font-size: var(--text-sm);
  }
  :global(:root[data-density="comfortable"]) .preview::before {
    content: none;
  }
</style>
