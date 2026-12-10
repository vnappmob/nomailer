<script lang="ts" module>
  export type { Module } from "./modules";

  /** One account icon under the modules (card ux-38, D50). */
  export interface RailAccount {
    id: number;
    initials: string;
    /** The tooltip: "<name> · <address>". */
    title: string;
    /** The colour token (1 to 8). */
    colour: number | null;
    /** The account's Inbox unread count. */
    unread: number;
    /** The account Mail is filtered on (D53): ringed in its colour in every module. */
    current: boolean;
  }
</script>

<script lang="ts">
  import Icon, { type IconName } from "./Icon.svelte";
  import type { Module } from "./modules";
  import { badgeText, reordered } from "./accounts";
  import { reorderAt, startsRowDrag, trackRowDrag, type ReorderTarget } from "./rowDrag";
  import { rovingToolbar } from "./roving";

  /**
   * The module rail (D28, D53): Mail at the top, the account icons under it
   * (one per own account, none with one account) in a region that scrolls,
   * and Calendar, Contacts and Settings pinned at the bottom. In Mail exactly
   * one of Mail or an account icon is selected: the icon filters the window
   * on that account (card ux-47).
   */
  let {
    current,
    filter = null,
    unread,
    accounts = [],
    onselect,
    onsettings,
    settingsTitle,
    onaccount,
    onaccountmenu,
    onreorder,
    onpeekenter,
    onpeekleave,
    onpeekopen,
  }: {
    current: Module;
    /** The account Mail is filtered on, or null for every account (D53). */
    filter?: number | null;
    /** Unread messages of every Inbox (All Inboxes), shown as a badge on Mail. */
    unread: number;
    /** The account icons, in the account order; none with one account. */
    accounts?: readonly RailAccount[];
    onselect: (module: Module) => void;
    onsettings: () => void;
    settingsTitle: string;
    /** An account icon was clicked. */
    onaccount?: (id: number) => void;
    /** The context menu of an account icon was asked for, at a point. */
    onaccountmenu?: (id: number, x: number, y: number) => void;
    /** An icon was dragged to a new place: the account ids in the new order. */
    onreorder?: (ids: number[]) => void;
    /** The pointer came onto the Calendar button (the calendar peek, card ux-118). */
    onpeekenter?: () => void;
    /** The pointer left the Calendar button. */
    onpeekleave?: () => void;
    /** Right-click, Shift+F10 or the Menu key on the Calendar button: the peek at once, with the focus in it. */
    onpeekopen?: (box: DOMRect) => void;
  } = $props();

  // ---- dragging an icon to reorder the accounts ------------------------------

  let dragging = $state<number | null>(null);
  /** Where the dragged icon would land: before this account, or null for the end. */
  let dropBefore = $state<number | null | undefined>(undefined);

  /**
   * A press on an icon: a reorder follows if the pointer moves. Pointer events,
   * not HTML5 drag and drop: the desktop shell's file-drop handler takes every
   * HTML5 drag in the window (`lib/rowDrag.ts`).
   */
  function press(e: PointerEvent, a: RailAccount) {
    if (!startsRowDrag(e) || accounts.length < 2) return;
    const ids = accounts.map((x) => x.id);
    trackRowDrag<ReorderTarget>(e, {
      label: () => a.title,
      at: (doc, x, y) => reorderAt(doc, "rail", ids, x, y),
      begin: () => (dragging = a.id),
      over: (t) => (dropBefore = t === null ? undefined : t.before),
      drop: (t) => {
        if (t === null) return;
        const next = reordered(ids, a.id, t.before);
        if (next.some((id, i) => id !== ids[i])) onreorder?.(next);
      },
      end: () => {
        dragging = null;
        dropBefore = undefined;
      },
    });
  }

  function menuKey(e: KeyboardEvent, id: number) {
    if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      e.preventDefault();
      const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
      onaccountmenu?.(id, box.right, box.top);
    }
  }

  // ---- the icon area scrolls and fades when the icons do not fit ------------

  let list = $state<HTMLElement | null>(null);
  let fades = $state(false);
  function measure() {
    if (!list) return;
    fades = list.scrollTop + list.clientHeight < list.scrollHeight - 1;
    fadesTop = list.scrollTop > 1;
  }
  $effect(() => {
    void accounts.length;
    const el = list;
    if (!el) return;
    measure();
    const seen = new ResizeObserver(measure);
    seen.observe(el);
    return () => seen.disconnect();
  });

  const BOTTOM: { id: Module; label: string; icon: IconName }[] = [
    { id: "calendar", label: "Calendar", icon: "calendar" },
    { id: "contacts", label: "Contacts", icon: "contacts" },
  ];
  /** The selected item: Mail only while no account is chosen (D53). */
  const mailSelected = $derived(current === "mail" && filter === null);
  /** More icons above the visible ones: the area fades at its top too. */
  let fadesTop = $state(false);
</script>

<nav class="rail" aria-label="Modules" use:rovingToolbar={"vertical"}>
  <button
    class="item"
    class:active={mailSelected}
    aria-current={mailSelected ? "page" : undefined}
    title={accounts.length > 0 ? "Mail: every account" : undefined}
    onclick={() => onselect("mail")}
  >
    <span class="icon-wrap"
      ><Icon name="mail" size={18} />{#if unread > 0}<span class="badge"
          >{badgeText(unread)}<span class="visually-hidden"> unread</span></span
        >{/if}</span
    >Mail
  </button>
  {#if accounts.length > 0}
    <span class="divider" aria-hidden="true"></span>
    <div
      class="accounts"
      class:fades
      class:fades-top={fadesTop}
      role="group"
      aria-label="Accounts"
      bind:this={list}
      data-reorder-group="rail"
      onscroll={measure}
      use:rovingToolbar={"vertical"}
    >
      {#each accounts as a (a.id)}
        {@const selected = current === "mail" && filter === a.id}
        <div
          class="slot"
          class:drop-before={dragging !== null && dropBefore === a.id}
          data-reorder={a.id}
          role="presentation"
        >
          <button
            class="account"
            class:current={a.current}
            class:selected
            class:lifted={dragging === a.id}
            style={a.colour === null ? "" : `--acct: var(--cal-${a.colour});`}
            title={a.title}
            aria-label="{a.title}{a.unread > 0 ? `, ${a.unread} unread` : ""}"
            aria-current={selected ? "page" : undefined}
            onpointerdown={(e) => press(e, a)}
            onclick={() => onaccount?.(a.id)}
            oncontextmenu={(e) => {
              e.preventDefault();
              onaccountmenu?.(a.id, e.clientX, e.clientY);
            }}
            onkeydown={(e) => menuKey(e, a.id)}
            >{a.initials}{#if a.unread > 0}<span class="acct-badge" aria-hidden="true">{badgeText(a.unread)}</span>{/if}</button
          >
        </div>
      {/each}
      <div
        class="slot end"
        class:drop-before={dragging !== null && dropBefore === null}
        data-reorder="-1"
        data-reorder-end
        role="presentation"
      ></div>
    </div>
  {:else}
    <span class="spacer"></span>
  {/if}
  <div class="bottom">
    {#each BOTTOM as m (m.id)}
      <button
        class="item"
        class:active={current === m.id}
        aria-current={current === m.id ? "page" : undefined}
        data-rail={m.id}
        onclick={() => onselect(m.id)}
        onpointerenter={m.id === "calendar" ? () => onpeekenter?.() : undefined}
        onpointerleave={m.id === "calendar" ? () => onpeekleave?.() : undefined}
        oncontextmenu={m.id === "calendar"
          ? (e) => {
              e.preventDefault();
              onpeekopen?.((e.currentTarget as HTMLElement).getBoundingClientRect());
            }
          : undefined}
        onkeydown={m.id === "calendar"
          ? (e) => {
              if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
                e.preventDefault();
                // The window's handler would open the message menu for the same key.
                e.stopPropagation();
                onpeekopen?.((e.currentTarget as HTMLElement).getBoundingClientRect());
              }
            }
          : undefined}
      >
        <Icon name={m.icon} size={18} />{m.label}
      </button>
    {/each}
    <button class="item" title={settingsTitle} onclick={onsettings}><Icon name="settings" size={18} />Settings</button>
  </div>
</nav>

<style>
  .rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3) 0;
    background: var(--rail);
    border-right: 1px solid var(--line);
  }
  .item {
    position: relative;
    flex-direction: column;
    gap: var(--space-1);
    width: 52px;
    min-height: 50px;
    padding: var(--space-2) 0;
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
    font-size: var(--text-xs);
  }
  .item:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }
  .item.active,
  .item.active:hover:not(:disabled) {
    background: var(--surface-selected);
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .item.active :global(.icon) {
    color: var(--accent);
  }
  /* The 3 px accent mark on the rail's edge. */
  .item.active::before {
    content: "";
    position: absolute;
    left: -6px;
    top: 10px;
    bottom: 10px;
    width: 3px;
    border-radius: var(--radius-full);
    background: var(--accent);
  }
  .icon-wrap {
    position: relative;
    display: inline-flex;
  }
  .badge {
    position: absolute;
    top: -6px;
    left: 11px;
    min-width: 16px;
    height: 16px;
    box-sizing: border-box;
    padding: 0 4px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-full);
    background: var(--accent);
    color: var(--accent-text);
    box-shadow: 0 0 0 2px var(--rail);
    font-size: 10px;
    font-weight: var(--weight-strong);
    font-variant-numeric: tabular-nums;
    line-height: 1;
  }
  .spacer {
    flex: 1;
  }
  /* Calendar, Contacts and Settings: pinned at the bottom, never shrunk (D53). */
  .bottom {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }
  /* ---- account icons (card ux-38, D50) ---- */
  .divider {
    flex: none;
    width: 32px;
    height: 1px;
    margin: var(--space-1) 0;
    background: var(--line-strong);
  }
  .accounts {
    /* Takes the height left between Mail and the bottom group, and scrolls (D53). */
    flex: 1 1 auto;
    min-height: 0;
    align-self: stretch;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    /* Room for the current ring and the badge, which reach past the circle. */
    padding: 6px 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    scrollbar-width: none;
  }
  .accounts.fades {
    mask-image: linear-gradient(to bottom, #000 85%, transparent);
  }
  .accounts.fades-top {
    mask-image: linear-gradient(to top, #000 85%, transparent);
  }
  .accounts.fades.fades-top {
    mask-image: linear-gradient(to bottom, transparent, #000 15%, #000 85%, transparent);
  }
  .slot {
    position: relative;
    flex: none;
  }
  .slot.end {
    width: 32px;
    height: 6px;
    margin-top: -10px;
  }
  /* The drop place: a 2 px accent line above the slot. */
  .slot.drop-before::before {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    top: -6px;
    height: 2px;
    border-radius: var(--radius-full);
    background: var(--accent);
  }
  .account {
    position: relative;
    width: 32px;
    height: 32px;
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: var(--radius-full);
    background: var(--acct, var(--accent));
    box-shadow: none;
    color: var(--accent-text);
    font-size: 12px;
    font-weight: var(--weight-strong);
    line-height: 1;
  }
  .account:hover:not(:disabled) {
    filter: brightness(1.08);
  }
  .account.current {
    box-shadow:
      0 0 0 2px var(--rail),
      0 0 0 4px var(--acct, var(--accent));
  }
  /* The chosen account in Mail: the rail's 3 px accent mark on its edge (D53). */
  .account.selected::before {
    content: "";
    position: absolute;
    left: -16px;
    top: 6px;
    bottom: 6px;
    width: 3px;
    border-radius: var(--radius-full);
    background: var(--accent);
  }
  .account.lifted {
    box-shadow: var(--shadow-2);
  }
  .acct-badge {
    position: absolute;
    top: -6px;
    right: -8px;
    min-width: 16px;
    height: 16px;
    box-sizing: border-box;
    padding: 0 4px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-full);
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 0 0 2px var(--rail);
    font-size: 10px;
    font-weight: var(--weight-strong);
    font-variant-numeric: tabular-nums;
    line-height: 1;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
