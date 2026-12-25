<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { CoreBridge, EmailRow, Message, SaveAllResult } from "../bridge";
  import AttachmentBar from "./AttachmentBar.svelte";
  import { autoHeight, FRAME_START_HEIGHT } from "./autoHeight";
  import RemoteNotice from "./RemoteNotice.svelte";
  import SensitivityBar from "./SensitivityBar.svelte";
  import { watchImages, type ImageChoice } from "./remoteImages";
  import { withZoom } from "./textZoom";
  import { addressLabel, longDate, shortDate } from "./format";
  import Icon from "./Icon.svelte";
  import LinkChip from "./LinkChip.svelte";
  import { linkHover, type HoveredLink } from "./linkHover";
  import TextParts from "./TextParts.svelte";
  import { textLinks } from "./textLinks";
  import { showLinks } from "./mailLinks";
  import { messageSandbox } from "./messageSandbox";
  import MessageHeader from "./MessageHeader.svelte";
  import { IS_MAC, shortcutFor, shortcutLabel } from "./shortcuts";
  import { CLICK_SLOP, conversationKey, expandedSet, headClickToggles, openingMessage, recall, remember, setAll } from "./threadView";

  let {
    bridge,
    rows,
    onopened,
    zoom = 100,
    epoch = 0,
    onprivacy,
    senderImages = true,
    accountId = null,
    oncompose,
    oncontact,
    onaddcontact,
    onattachment,
    onsaveall,
    ondragattachment,
  }: {
    bridge: CoreBridge;
    /** The sender's initials or photo in each message's header. */
    senderImages?: boolean;
    /** The account whose address books the sender card reads; no card without one. */
    accountId?: number | null;
    oncompose?: (to: string) => void;
    oncontact?: (contactId: number) => void;
    onaddcontact?: (name: string | null, email: string) => void;
    /** Saves or opens an attachment of a message; resolves to a short status text. */
    onattachment: (emailId: number, index: number, open: boolean) => Promise<string | null>;
    /** Saves attachments of a message into one folder (card ux-26); no "Save all…" without it. */
    onsaveall?: (emailId: number, indexes: number[]) => Promise<SaveAllResult | null>;
    /** Starts dragging an attachment of a message out of the window as a file (desktop only). */
    ondragattachment?: (emailId: number, index: number) => void;
    /** Opens Settings, Privacy. */
    onprivacy?: () => void;
    /** Changes when the privacy settings change: loaded messages are rendered again (card ux-45). */
    epoch?: number;
    /** Text zoom of the messages, in percent (card p4-22). */
    zoom?: number;
    /** The messages of one conversation, oldest first. */
    rows: EmailRow[];
    /** A message was expanded; the shell marks it read. */
    onopened: (row: EmailRow) => void;
  } = $props();

  // Which messages are expanded: the rule in threadView.ts, then the user's
  // own choices, remembered per conversation for the app session (T2).
  const key = $derived(conversationKey(rows));
  // svelte-ignore state_referenced_locally
  let overrides = $state<Map<number, boolean>>(recall(conversationKey(rows)));
  let shownKey: number | null = null;
  $effect.pre(() => {
    if (key !== shownKey) {
      shownKey = key;
      overrides = recall(key);
    }
  });
  const expanded = $derived(expandedSet(rows, overrides));

  function choose(next: Map<number, boolean>) {
    overrides = next;
    remember(key, next);
  }

  function toggle(row: EmailRow) {
    const open = !expanded.has(row.id);
    choose(new Map(overrides).set(row.id, open));
    if (open && row.unread) onopened(row);
  }

  /** Where the pointer was pressed on a header; read only, so selection stays the browser's. */
  let pressedAt: { x: number; y: number } | null = null;

  function headPress(e: PointerEvent) {
    pressedAt = { x: e.clientX, y: e.clientY };
  }

  /**
   * A click on a message's header (ux-46): the rule is `headClickToggles`.
   * Only reads where the click landed and the selection the browser made;
   * selection, hover and focus stay the browser's own.
   */
  function headClick(e: MouseEvent, row: EmailRow, open: boolean) {
    const head = e.currentTarget as HTMLElement;
    const target = e.target instanceof Element ? e.target : null;
    const control = target?.closest("button, a, input, select, textarea, [role='dialog'], [role='menu']");
    const text = target?.closest(".selectable");
    const toggles = headClickToggles({
      expanded: open,
      onControl: !!control && head.contains(control),
      onText: !!text && head.contains(text),
      selecting:
        e.detail > 1 ||
        (pressedAt !== null && Math.hypot(e.clientX - pressedAt.x, e.clientY - pressedAt.y) > CLICK_SLOP),
    });
    pressedAt = null;
    if (toggles) toggle(row);
  }

  function all(open: boolean) {
    if (open) for (const r of rows) if (r.unread && !expanded.has(r.id)) onopened(r);
    choose(setAll(rows, open));
  }

  // T1: one scroll for the whole conversation. A message's body is loaded
  // and its frame made only when the card comes near the visible part of
  // the pane, so a long conversation does not render every frame at once.
  let scroller = $state<HTMLDivElement | null>(null);
  let near = $state<Set<number>>(new Set());
  let loaded = $state<Record<number, Message | string>>({});
  // The hover chip and the links of the loaded messages (card ux-101).
  let hovered = $state<HoveredLink | null>(null);
  let hoveredIn: number | null = null;
  /** A frame's report: a link replaces the chip, and only the frame that showed it clears it. */
  function hover(id: number, link: HoveredLink | null) {
    if (link) {
      hovered = link;
      hoveredIn = id;
    } else if (hoveredIn === id) {
      hovered = null;
      hoveredIn = null;
    }
  }
  $effect(() => {
    const stops = Object.values(loaded).map((m) => (typeof m === "object" ? showLinks(m.links) : () => {}));
    return () => stops.forEach((stop) => stop());
  });
  let watcher: IntersectionObserver | null = null;

  function watch(card: HTMLElement, id: number) {
    watcher?.observe(card);
    card.dataset.id = String(id);
    return { destroy: () => watcher?.unobserve(card) };
  }

  $effect(() => {
    for (const id of expanded) {
      if (!near.has(id) || loaded[id] !== undefined) continue;
      loaded[id] = "Loading the message…";
      bridge
        .loadMessage(id)
        .then((m) => {
          loaded[id] = m;
        })
        .catch((e) => {
          loaded[id] = e instanceof Error ? e.message : String(e);
        });
    }
  });

  // A privacy change renders the loaded messages again under the new
  // settings; each keeps its current document until the new one arrives.
  // svelte-ignore state_referenced_locally
  let seenEpoch = epoch;
  $effect(() => {
    if (epoch === seenEpoch) return;
    seenEpoch = epoch;
    renderAgain();
  });

  function renderAgain() {
    for (const [key, m] of Object.entries(loaded)) {
      if (typeof m !== "object") continue;
      const id = Number(key);
      bridge
        .loadMessage(id)
        .then((next) => {
          loaded[id] = next;
        })
        .catch(() => undefined);
    }
  }

  /** Allowed images each frame could not load (card ux-45). */
  let failed = $state<Record<number, number>>({});
  /** Why a choice about a message's images failed. */
  let imageErrors = $state<Record<number, string>>({});

  /** "Show images" on one message, or trusting its sender or domain (D52). */
  async function chooseImages(row: EmailRow, m: Message, choice: ImageChoice) {
    delete imageErrors[row.id];
    try {
      const sender = m.from[0]?.email;
      if (choice === "sender" && sender) await bridge.allowImagesFrom(sender);
      if (choice === "domain" && m.trustDomain) await bridge.allowImagesFromDomain(m.trustDomain);
      loaded[row.id] = await bridge.loadMessage(row.id, choice === "message");
      // Other messages from the same sender or domain follow.
      if (choice !== "message") renderAgain();
    } catch (e) {
      imageErrors[row.id] = e instanceof Error ? e.message : String(e);
    }
  }

  // The view opens at the first unread message, else the newest, and keeps
  // it in place while the frames above it grow, until the user scrolls.
  let pinned: number | null = null;

  function align() {
    if (pinned === null || !scroller) return;
    const card = scroller.querySelector<HTMLElement>(`:scope > [data-id="${pinned}"]`);
    if (!card) return;
    if (rows[0]?.id === pinned) {
      scroller.scrollTop = 0;
      return;
    }
    scroller.scrollTop += card.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 8;
  }

  function release() {
    pinned = null;
  }

  onMount(() => {
    watcher = new IntersectionObserver(
      (entries) => {
        let next: Set<number> | null = null;
        for (const e of entries) {
          const id = Number((e.target as HTMLElement).dataset.id);
          if (e.isIntersecting && !near.has(id)) (next ??= new Set(near)).add(id);
        }
        if (next) near = next;
      },
      { root: scroller, rootMargin: "800px 0px" },
    );
    for (const card of scroller?.querySelectorAll<HTMLElement>(":scope > .card") ?? []) watcher.observe(card);
    pinned = openingMessage(rows);
    void tick().then(align);
    return () => watcher?.disconnect();
  });

  function keydown(e: KeyboardEvent) {
    const t = e.target;
    if (t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName))) return;
    const action = shortcutFor(e, IS_MAC);
    if (action === "expandAll" || action === "collapseAll") {
      e.preventDefault();
      all(action === "expandAll");
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<!-- svelte-ignore a11y_no_static_element_interactions (scrolling by hand releases the opening position) -->
<div
  class="thread"
  aria-label="Conversation, {rows.length} messages"
  bind:this={scroller}
  onwheel={release}
  onpointerdown={release}
  onkeydown={release}
  ontouchmove={release}
>
  <div class="tools">
    <button class="quiet" title="Expand all ({shortcutLabel("expandAll", IS_MAC)})" disabled={expanded.size === rows.length} onclick={() => all(true)}
      ><Icon name="chevronDown" size={14} />Expand all</button
    >
    <button class="quiet" title="Collapse all ({shortcutLabel("collapseAll", IS_MAC)})" disabled={expanded.size === 0} onclick={() => all(false)}
      ><Icon name="chevronRight" size={14} />Collapse all</button
    >
  </div>
  {#each rows as row (row.id)}
    {@const open = expanded.has(row.id)}
    {@const m = loaded[row.id]}
    {@const sender = (typeof m === "object" ? m.from[0] : undefined) ?? row.from[0] ?? null}
    {@const label = sender ? addressLabel(sender) : "(unknown sender)"}
    <section class="card message-card" class:unread={row.unread} class:open use:watch={row.id}>
      <!-- The toggle is the keyboard's and the screen reader's way to expand
           and collapse; it stays the same element in both states, so the
           focus stays on it. A click on the header is a shortcut for the
           pointer that leaves text selection alone (ux-46). -->
      <button
        class="toggle quiet icon-only"
        aria-expanded={open}
        aria-label="Message from {label}, {longDate(row.receivedAt)}"
        title={open ? "Collapse" : "Expand"}
        onclick={() => toggle(row)}><Icon name={open ? "chevronDown" : "chevronRight"} size={14} /></button
      >
      <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
      <div class="head" class:collapsed={!open} onpointerdown={headPress} onclick={(e) => headClick(e, row, open)}>
        {#if open}
          <MessageHeader
            {bridge}
            {sender}
            to={typeof m === "object" ? m.to : []}
            cc={typeof m === "object" ? m.cc : []}
            date={(typeof m === "object" ? m.date : null) ?? row.receivedAt}
            {senderImages}
            {accountId}
            {oncompose}
            {oncontact}
            {onaddcontact}
            emailId={row.id}
            unsubscribe={typeof m === "object" ? (m.unsubscribe ?? null) : null}
            importance={(typeof m === "object" ? m.importance : null) ?? row.importance ?? null}
          />
        {:else}
          <span class="from selectable">{label}</span>
          <span class="snippet selectable">{row.preview ?? ""}</span>
          <span class="date selectable" title={longDate(row.receivedAt)}
            >{#if row.flagged}<span class="flag" title="Flagged"><Icon name="flag" size={12} /></span>{/if}{shortDate(row.receivedAt)}</span
          >
        {/if}
      </div>
      {#if open}
        {#if typeof m === "object"}
          {#if m.attachments.length > 0}
            <!-- The row of the reading pane, under the header and before the body. -->
            <div class="files">
              <AttachmentBar
                {bridge}
                emailId={row.id}
                attachments={m.attachments}
                onattachment={(index, opening) => onattachment(row.id, index, opening)}
                onsaveall={onsaveall && ((indexes) => onsaveall(row.id, indexes))}
                ondrag={ondragattachment && ((index) => ondragattachment(row.id, index))}
              />
            </div>
          {/if}
          {#if m.sensitivity}<SensitivityBar level={m.sensitivity} />{/if}
          {#if m.html}
            <RemoteNotice
              message={m}
              failed={failed[row.id] ?? 0}
              compact
              onchoose={(choice) => void chooseImages(row, m, choice)}
              onsettings={onprivacy}
            />
            {#if imageErrors[row.id]}<p class="image-error" role="alert">{imageErrors[row.id]}</p>{/if}
            <!--
              Sanitized in the core (invariant 7). No scripts, forms, popups or
              navigation of the window; `allow-same-origin` lets the pane read
              the document's height, so the frame is as tall as the message
              (decision D36). Never add `allow-scripts` beside it.
            -->
            <iframe
              class="body"
              title="Message body"
              sandbox={messageSandbox(bridge)}
              referrerpolicy="no-referrer"
              srcdoc={withZoom(m.html, zoom)}
              use:autoHeight={align}
              use:watchImages={(n) => (failed[row.id] = n)}
              use:linkHover={(h) => hover(row.id, h)}
            ></iframe>
          {:else}
            <pre class="body text selectable" use:textLinks={(h) => hover(row.id, h)}><TextParts message={m} /></pre>
          {/if}
        {:else}
          <p class="muted pending" style:min-height="{FRAME_START_HEIGHT}px">{m ?? "Loading the message…"}</p>
        {/if}
      {/if}
    </section>
  {/each}
  <LinkChip {hovered} anchor={scroller} />
</div>

<style>
  /* Conversation: one card per message, stacked on the canvas. */
  .thread {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 var(--space-6) var(--space-6);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  /* A card is as tall as its message; only the conversation scrolls (T1).
     Not `overflow: hidden`: the contact card opens over its edge (ux-46);
     the body rounds its own bottom corners. */
  .card {
    flex: none;
    position: relative;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-1);
  }
  /* The native rule in app.css gives every element `overscroll-behavior:
     contain`, which would stop WebKit from passing a wheel over the card on
     to the conversation (ux-04). The selector outweighs that rule's
     `:root[data-native]`. */
  .thread > .card {
    overscroll-behavior: auto;
  }
  .card.unread::before {
    content: "";
    position: absolute;
    left: 7px;
    top: 17px;
    width: 6px;
    height: 6px;
    border-radius: var(--radius-full);
    background: var(--accent);
  }
  /* The header of an expanded message is the shared message header; a
     collapsed one is a single line: sender, preview, date (ux-03, ux-46). */
  .head {
    padding: var(--space-4) calc(var(--control-h) + var(--space-3)) var(--space-4) var(--space-5);
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
  }
  .head.collapsed {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    min-height: 40px;
    box-sizing: border-box;
    padding-top: var(--space-1);
    padding-bottom: var(--space-1);
    border-radius: var(--radius-lg);
    font-size: var(--text-md);
  }
  .head.collapsed:hover {
    background: var(--surface-hover);
  }
  /* The collapsed line reads as a row: the arrow, not the text cursor, though its text can be selected. */
  .collapsed .selectable {
    cursor: default;
  }
  .unread .from {
    font-weight: var(--weight-strong);
  }
  .from {
    flex-shrink: 0;
    color: var(--text);
  }
  .snippet {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-tertiary);
  }
  .date {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    margin-left: auto;
    flex-shrink: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
  }
  .flag {
    display: inline-flex;
    color: var(--flag);
  }
  /* At the end of the header line, in the space the header leaves for it. */
  .toggle {
    position: absolute;
    z-index: 1;
    top: calc((40px - var(--control-h)) / 2);
    right: var(--space-2);
    width: var(--control-h);
    padding: 0;
    color: var(--text-secondary);
  }
  .open > .toggle {
    top: var(--space-4);
  }
  /* Under the header, which already ends with its own padding. */
  .files {
    margin-top: calc(-1 * var(--space-3));
    padding: 0 var(--space-5) var(--space-4);
  }
  .body {
    display: block;
    border: 0;
    border-top: 1px solid var(--line);
    border-radius: 0 0 var(--radius-lg) var(--radius-lg);
    width: 100%;
    background: #ffffff;
  }
  .text {
    box-sizing: border-box;
    margin: 0;
    padding: var(--space-3) var(--space-5) var(--space-5);
    white-space: pre-wrap;
    font-family: var(--font-ui);
    background: transparent;
  }
  .image-error {
    margin: 0 var(--space-5) var(--space-3);
    font-size: var(--text-sm);
    color: var(--danger);
  }
  .muted {
    padding: var(--space-3) var(--space-5);
  }
  .pending {
    margin: 0;
    box-sizing: border-box;
    color: var(--text-tertiary);
  }
  .tools {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-1);
    padding-top: var(--space-2);
  }
  .tools button {
    min-height: var(--control-h-sm);
    padding: 0 var(--space-3);
    font-size: var(--text-sm);
  }
</style>
