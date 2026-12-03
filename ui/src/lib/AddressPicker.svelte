<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { AddressBook, CoreBridge } from "../bridge";
  import { initials, senderTint } from "./format";
  import {
    addToBox,
    contactRows,
    directoryRows,
    filterRows,
    groupRows,
    rangeKeys,
    resolveRow,
    type PickerBox,
    type PickerRow,
  } from "./addressPicker";
  import type { Recipient } from "./recipients";

  /**
   * "Select recipients" (card ux-25, D70): the composer's address book. One
   * source at a time (an address book or the Directory), a search box, a
   * multi-select list, and To, Cc and Bcc buttons that move the selected rows
   * into three boxes; OK hands the boxes to the composer, Cancel changes
   * nothing. Reads the local store only.
   */
  let {
    bridge,
    accountId,
    initialBox = "to",
    onapply,
    oncancel,
  }: {
    bridge: CoreBridge;
    accountId: number;
    /** The field of the label that was clicked; where Enter and a double click add. */
    initialBox?: PickerBox;
    onapply: (boxes: Record<PickerBox, Recipient[]>) => void;
    oncancel: () => void;
  } = $props();

  type Source = { key: string; name: string; book: AddressBook | null };

  let sources = $state<Source[]>([]);
  let sourceKey = $state("");
  let rows = $state<PickerRow[]>([]);
  let loading = $state(true);
  let query = $state("");
  let selected = $state<string[]>([]);
  let activeKey = $state<string | null>(null);
  let anchor: string | null = null;
  let boxes = $state<Record<PickerBox, Recipient[]>>({ to: [], cc: [], bcc: [] });
  let status = $state("");
  let busy = $state(false);
  let loadedOnce = $state(false);
  let search = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLUListElement | null>(null);
  let dialogEl = $state<HTMLDivElement | null>(null);
  const uid = Math.random().toString(36).slice(2, 8);
  let asked = 0;

  const shown = $derived(filterRows(rows, query));
  const order = $derived(shown.map((r) => r.key));
  const BOXES: { id: PickerBox; label: string }[] = [
    { id: "to", label: "To" },
    { id: "cc", label: "Cc" },
    { id: "bcc", label: "Bcc" },
  ];
  const total = $derived(boxes.to.length + boxes.cc.length + boxes.bcc.length);

  /** Moves the node under the body, out of a transformed floating composer that would contain a fixed backdrop. */
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return { destroy: () => node.remove() };
  }

  onMount(() => {
    void (async () => {
      const list: Source[] = [];
      const books = await bridge.listAddressBooks(accountId).catch(() => []);
      for (const b of books) list.push({ key: `b${b.id}`, name: b.name, book: b });
      const dir = await bridge.directoryList(accountId).catch(() => null);
      if (dir?.state === "listed" && dir.entries.length > 0) list.push({ key: "dir", name: "Directory", book: null });
      sources = list;
      loadedOnce = true;
      const first = list.find((s) => s.book?.isDefault) ?? list[0];
      if (first) sourceKey = first.key;
      else loading = false;
    })();
    search?.focus();
  });

  $effect(() => {
    const src = sources.find((s) => s.key === sourceKey);
    if (src) void load(src);
  });

  async function load(src: Source) {
    const mine = ++asked;
    loading = true;
    try {
      let next: PickerRow[];
      if (src.book) {
        const contacts = await bridge.listContacts(accountId, src.book.id, "");
        next = [...groupRows(src.book.groups), ...contactRows(contacts)];
      } else {
        next = directoryRows((await bridge.directoryList(accountId)).entries);
      }
      if (mine !== asked) return;
      rows = next;
    } catch {
      if (mine === asked) rows = [];
    }
    if (mine !== asked) return;
    selected = [];
    anchor = null;
    activeKey = null;
    loading = false;
  }

  // The active row stays one that is shown.
  $effect(() => {
    if (activeKey !== null && !order.includes(activeKey)) activeKey = order[0] ?? null;
  });

  const isSelected = (key: string) => selected.includes(key);

  function click(e: MouseEvent, key: string) {
    activeKey = key;
    if (e.shiftKey && anchor) {
      selected = rangeKeys(order, anchor, key);
    } else if (e.metaKey || e.ctrlKey) {
      toggle(key);
    } else {
      selected = [key];
      anchor = key;
    }
    listEl?.focus();
  }

  function toggle(key: string) {
    selected = isSelected(key) ? selected.filter((k) => k !== key) : [...selected, key];
    anchor = key;
  }

  function move(delta: number, extend: boolean) {
    if (order.length === 0) return;
    const at = activeKey === null ? (delta > 0 ? -1 : order.length) : order.indexOf(activeKey);
    const key = order[Math.max(0, Math.min(order.length - 1, at + delta))]!;
    const was = activeKey;
    activeKey = key;
    if (extend) {
      anchor = anchor ?? was ?? key;
      selected = rangeKeys(order, anchor, key);
    }
    void tick().then(() => document.getElementById(`${uid}-r-${key}`)?.scrollIntoView({ block: "nearest" }));
  }

  function listKeys(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      move(e.key === "ArrowDown" ? 1 : -1, e.shiftKey);
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      move(e.key === "Home" ? -order.length : order.length, e.shiftKey);
    } else if (e.key === " " && activeKey !== null) {
      e.preventDefault();
      toggle(activeKey);
    } else if (mod && e.key.toLowerCase() === "a") {
      e.preventDefault();
      selected = [...order];
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (selected.length === 0 && activeKey !== null) selected = [activeKey];
      void add(initialBox);
    }
  }

  async function add(box: PickerBox) {
    const picked = rows.filter((r) => selected.includes(r.key));
    if (picked.length === 0 || busy) return;
    busy = true;
    let skipped = 0;
    let before = boxes[box].length;
    let next = boxes[box];
    try {
      for (const row of picked) {
        const r = await resolveRow(bridge, row);
        skipped += r.skipped;
        next = addToBox(next, r.recipients);
      }
      boxes = { ...boxes, [box]: next };
      const added = next.length - before;
      const label = BOXES.find((b) => b.id === box)!.label;
      status =
        `${added} added to ${label}.` +
        (skipped > 0 ? ` ${skipped} without an email address skipped.` : "");
      selected = [];
      anchor = null;
    } catch {
      status = "Could not read the selected entries. Try again.";
    } finally {
      busy = false;
    }
  }

  function removeFrom(box: PickerBox, index: number) {
    boxes = { ...boxes, [box]: boxes[box].filter((_, i) => i !== index) };
  }

  function dialogKeys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    } else if (e.key === "Tab" && dialogEl) {
      const items = [
        ...dialogEl.querySelectorAll<HTMLElement>("button:not([disabled]), input, select, [tabindex='0']"),
      ].filter((el) => el.offsetParent !== null);
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  }

  function searchKeys(e: KeyboardEvent) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      listEl?.focus();
      if (activeKey === null) move(1, false);
    }
  }

  const kindText: Record<PickerRow["kind"], string> = {
    contact: "Contact",
    group: "Contact group",
    person: "Directory",
    list: "Distribution list",
  };
</script>

<div class="backdrop" use:portal>
  <div
    class="dialog dlg-m picker"
    role="dialog"
    aria-modal="true"
    aria-labelledby="{uid}-title"
    tabindex="-1"
    bind:this={dialogEl}
    onkeydown={dialogKeys}
  >
    <h2 id="{uid}-title">Select recipients</h2>

    <div class="find">
      <label class="look">
        <span>Look in</span>
        <select bind:value={sourceKey} disabled={sources.length === 0}>
          {#each sources as s (s.key)}<option value={s.key}>{s.name}</option>{/each}
        </select>
      </label>
      <label class="q">
        <span class="visually-hidden">Search by name or address</span>
        <input
          type="search"
          placeholder="Search by name or address"
          bind:this={search}
          bind:value={query}
          onkeydown={searchKeys}
          autocomplete="off"
          spellcheck="false"
        />
      </label>
    </div>

    <ul
      class="rows"
      role="listbox"
      aria-label="Entries"
      aria-multiselectable="true"
      aria-activedescendant={activeKey ? `${uid}-r-${activeKey}` : undefined}
      tabindex="0"
      bind:this={listEl}
      onkeydown={listKeys}
      onfocus={() => {
        if (activeKey === null && order.length > 0) activeKey = order[0]!;
      }}
    >
      {#each shown as r (r.key)}
        <!-- The listbox owns the keyboard (aria-activedescendant); the row handles the pointer. -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          id="{uid}-r-{r.key}"
          role="option"
          aria-selected={isSelected(r.key)}
          class:selected={isSelected(r.key)}
          class:active={activeKey === r.key}
          onclick={(e) => click(e, r.key)}
          ondblclick={() => {
            selected = [r.key];
            void add(initialBox);
          }}
        >
          <span class="avatar tint-{senderTint({ name: r.name, email: r.email ?? r.name })}" aria-hidden="true"
            >{initials({ name: r.name, email: r.email ?? "" })}</span
          >
          <span class="lines">
            <span class="primary-line">{r.name}</span>
            <span class="secondary-line"><span class="visually-hidden">{kindText[r.kind]}. </span>{r.detail}</span>
          </span>
        </li>
      {/each}
      {#if shown.length === 0}
        <li class="empty" role="presentation">
          {#if loading}
            Loading…
          {:else if loadedOnce && sources.length === 0}
            No address books or directory to list. Type addresses in the message instead.
          {:else if query.trim() !== ""}
            Nothing matches “{query.trim()}”.
          {:else}
            Nothing to show here yet.
          {/if}
        </li>
      {/if}
    </ul>

    <div class="adders" role="group" aria-label="Add the selected entries to">
      {#each BOXES as b (b.id)}
        <button type="button" disabled={selected.length === 0 || busy} onclick={() => void add(b.id)}>{b.label} →</button>
      {/each}
      <span class="count muted" aria-hidden="true">{selected.length > 0 ? `${selected.length} selected` : ""}</span>
    </div>

    <div class="boxes">
      {#each BOXES as b (b.id)}
        <div class="box" role="group" aria-label="{b.label} recipients">
          <span class="box-label">{b.label}</span>
          <span class="chips">
            {#each boxes[b.id] as r, i (i + r.email)}
              <span class="chip" title={r.email}>
                <span class="chip-name">{r.name ?? r.email}</span>
                <button type="button" class="chip-x" aria-label="Remove {r.name ?? r.email} from {b.label}" onclick={() => removeFrom(b.id, i)}>×</button>
              </span>
            {:else}
              <span class="muted none">None</span>
            {/each}
          </span>
        </div>
      {/each}
    </div>

    <p class="status muted" role="status" aria-live="polite">{status}</p>

    <div class="actions">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="button" class="primary" onclick={() => onapply(boxes)} disabled={total === 0}>OK</button>
    </div>
  </div>
</div>

<style>
  .picker {
    display: grid;
    gap: var(--space-3);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .find {
    display: flex;
    gap: var(--space-3);
    align-items: center;
  }
  .look {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    color: var(--text-tertiary);
    white-space: nowrap;
  }
  .q {
    flex: 1;
  }
  .q input {
    width: 100%;
    box-sizing: border-box;
  }
  .rows {
    box-sizing: border-box;
    height: 16rem;
    margin: 0;
    padding: var(--space-2);
    overflow: auto;
    list-style: none;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
  }
  .rows:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  [role="option"] {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    cursor: default;
    user-select: none;
  }
  [role="option"].selected {
    background: var(--accent);
    color: var(--accent-text);
  }
  [role="option"].selected .secondary-line {
    color: var(--accent-text);
    opacity: 0.85;
  }
  .rows:focus-visible [role="option"].active {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .empty {
    padding: var(--space-4);
    color: var(--text-tertiary);
    text-align: center;
  }
  .lines {
    display: grid;
    min-width: 0;
  }
  .primary-line {
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
  }
  .secondary-line {
    overflow: hidden;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .adders {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  .count {
    margin-left: auto;
    font-size: var(--text-sm);
  }
  .boxes {
    display: grid;
    gap: var(--space-2);
  }
  .box {
    display: grid;
    grid-template-columns: 2.5rem 1fr;
    gap: var(--space-2);
    align-items: start;
    min-height: 2rem;
    padding: var(--space-2) var(--space-3);
    background: var(--surface-sunken);
    border-radius: var(--radius-md);
  }
  .box-label {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    padding-top: 2px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    padding: 1px var(--space-2) 1px var(--space-3);
    border-radius: var(--radius-full);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    font-size: var(--text-md);
  }
  .chip-x {
    min-height: 0;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-full);
    background: transparent;
    box-shadow: none;
    color: var(--text-tertiary);
    line-height: 1;
  }
  .none {
    font-size: var(--text-sm);
  }
  .status {
    min-height: 1.2em;
    margin: 0;
    font-size: var(--text-sm);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
  .avatar {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-full);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
  }
  .tint-1 { background: var(--cal-1-soft); color: var(--cal-1-text); }
  .tint-2 { background: var(--cal-2-soft); color: var(--cal-2-text); }
  .tint-3 { background: var(--cal-3-soft); color: var(--cal-3-text); }
  .tint-4 { background: var(--cal-4-soft); color: var(--cal-4-text); }
</style>
