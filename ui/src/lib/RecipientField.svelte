<script lang="ts">
  import { tick } from "svelte";
  import type { CoreBridge, Suggestion } from "../bridge";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";
  import { suggestionRecipients } from "./checkNames";
  import { initials, senderTint } from "./format";
  import { boxAt, dropIndex, fieldOf, registerField } from "./recipientFields";
  import {
    addRecipients,
    BOXES,
    formatRecipients,
    isUnresolved,
    moveRecipient,
    parseRecipients,
    recipientText,
    withoutIndex,
    type Box,
    type Boxes,
    type Recipient,
  } from "./recipients";

  /**
   * A recipient field: the addresses of the draft's text as chips, and an
   * input at the end with suggestions from contacts and recent senders. The
   * suggestions are read from the local store, so the field works offline.
   * The value stays the text the draft stores ("Name <address>, ...").
   *
   * Card ux-95 (D89): a chip is edited by double-click, dragged between the
   * fields of the composer, chosen with the arrow keys, and has a menu; a
   * suggestion of the Recent group can be removed.
   */
  let {
    bridge,
    accountId,
    id,
    label,
    value = $bindable(),
    onchange,
    note,
    placeholder,
    group = id,
    box = "to",
    external,
    oncheck,
    onwantcopies,
    oncontact,
  }: {
    bridge: CoreBridge;
    accountId: number;
    /** The id of the input, for the label. */
    id: string;
    label: string;
    value: string;
    onchange: () => void;
    /** Short text shown on a chip, such as a meeting attendee's answer. */
    note?: (email: string) => string | null;
    /** Shown while the field is empty. */
    placeholder?: string;
    /** The composer this field belongs to; chips move between its fields. */
    group?: string;
    box?: Box;
    /** True for an address outside the user's organization (card ux-95). */
    external?: (email: string) => boolean;
    /** Check names without sending, from the chip menu. */
    oncheck?: () => void;
    /** Shows the Cc and Bcc fields, when a chip is moved to one that is hidden. */
    onwantcopies?: () => void;
    /** Add to contacts or Open contact; `contactId` is null for an address that is no contact. Left out where the window cannot open Contacts. */
    oncontact?: (name: string | null, email: string, contactId: number | null) => void;
  } = $props();

  const list = $derived(parseRecipients(value));
  let text = $state("");
  let suggestions = $state<Suggestion[]>([]);
  let active = $state(0);
  let open = $state(false);
  let asked = 0;
  let input: HTMLInputElement | undefined = $state();
  let fieldEl: HTMLElement | undefined = $state();

  /** The chip chosen with the keyboard or a click. */
  let selected = $state<number | null>(null);
  /** The chip turned back into text: its position and the text. */
  let editing = $state<{ index: number; text: string } | null>(null);
  let editInput: HTMLInputElement | undefined = $state();
  /** The position a dragged chip would be dropped at in this field, or null. */
  let hotAt = $state<number | null>(null);
  /** The chip being dragged from this field. */
  let dragFrom = $state<number | null>(null);
  let menu = $state<{ x: number; y: number; index: number; contact: number | null | undefined } | null>(null);

  /** What the suggestions are for: the text of the chip being edited, else the typed text. */
  const typed = $derived(editing ? editing.text : text);

  function set(next: Recipient[]) {
    value = formatRecipients(next);
    onchange();
  }

  $effect(() => {
    if (!fieldEl) return;
    return registerField(group, box, {
      list: () => parseRecipients(value),
      set,
      hot: (i) => (hotAt = i),
    });
  });

  function remove(index: number) {
    set(withoutIndex(list, index));
    selected = null;
    input?.focus();
  }

  /** Turns typed text into chips; text that is not an address becomes an invalid chip the user can see. */
  function commitText(raw: string) {
    const parsed = parseRecipients(raw);
    if (parsed.length === 0) return;
    set(addRecipients(list, parsed));
    text = "";
    close();
  }

  function close() {
    open = false;
    suggestions = [];
    asked += 1;
  }

  async function ask() {
    const q = typed.trim();
    if (q === "") return close();
    const mine = ++asked;
    try {
      const found = await bridge.suggestRecipients(accountId, q);
      if (mine !== asked) return;
      suggestions = found;
      active = 0;
      open = found.length > 0;
    } catch {
      if (mine === asked) close();
    }
  }

  function choose(s: Suggestion) {
    const add = suggestionRecipients(s);
    if (editing) {
      const at = editing.index;
      editing = null;
      const rest = withoutIndex(list, at);
      const have = new Set(rest.map((r) => r.email.toLowerCase()));
      set([...rest.slice(0, at), ...add.filter((r) => !have.has(r.email.toLowerCase())), ...rest.slice(at)]);
    } else {
      set(addRecipients(list, add));
      text = "";
    }
    close();
    input?.focus();
  }

  /** Removes a Recent suggestion until mail naming it arrives again (card ux-95, D89). */
  async function dismiss(s: Suggestion) {
    if (s.kind !== "recent") return;
    try {
      await bridge.dismissSuggestion(accountId, s.email);
    } catch {
      return;
    }
    const at = suggestions.indexOf(s);
    if (at === -1) return;
    suggestions = suggestions.filter((x) => x !== s);
    if (suggestions.length === 0) close();
    else active = Math.min(active, suggestions.length - 1);
  }

  function oninput() {
    selected = null;
    // A comma or semicolon ends an entry, as when pasting a list.
    if (/[,;]\s*$/.test(text)) {
      commitText(text);
      return;
    }
    void ask();
  }

  /** Arrow keys, Enter and Escape of the suggestions; true when the key was used. */
  function suggestionKey(e: KeyboardEvent): boolean {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!open) return false;
      e.preventDefault();
      const n = suggestions.length;
      active = (active + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
      return true;
    }
    if ((e.key === "Backspace" || e.key === "Delete") && e.shiftKey && open) {
      const s = suggestions[active];
      if (s?.kind === "recent") {
        e.preventDefault();
        void dismiss(s);
        return true;
      }
    }
    if ((e.key === "Enter" || e.key === "Tab") && !e.metaKey && !e.ctrlKey && open) {
      const s = suggestions[active];
      if (s) {
        e.preventDefault();
        choose(s);
        return true;
      }
    }
    if (e.key === "Escape" && open) {
      e.preventDefault();
      e.stopPropagation();
      close();
      return true;
    }
    return false;
  }

  function copyChip(index: number): void {
    const r = list[index];
    if (!r) return;
    try {
      void navigator.clipboard?.writeText(recipientText(r));
    } catch {
      // Without clipboard access the copy is skipped.
    }
  }

  function keydown(e: KeyboardEvent) {
    if (suggestionKey(e)) return;
    if (selected !== null && text === "") {
      const i = selected;
      const mod = e.metaKey || e.ctrlKey;
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        selected = Math.max(0, i - 1);
        return;
      }
      if (e.key === "ArrowRight") {
        e.preventDefault();
        selected = i + 1 >= list.length ? null : i + 1;
        return;
      }
      if (e.key === "Backspace" || e.key === "Delete") {
        e.preventDefault();
        remove(i);
        return;
      }
      if (e.key === "Enter" && !mod) {
        e.preventDefault();
        startEdit(i);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        selected = null;
        return;
      }
      if (mod && (e.key === "c" || e.key === "x")) {
        e.preventDefault();
        copyChip(i);
        if (e.key === "x") remove(i);
        return;
      }
      if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
        e.preventDefault();
        void openMenuAt(i);
        return;
      }
    }
    if (e.key === "ArrowLeft" && text === "" && list.length > 0 && selected === null) {
      e.preventDefault();
      selected = list.length - 1;
    } else if ((e.key === "Enter" || e.key === "Tab") && (e.metaKey || e.ctrlKey)) {
      // Send shortcut: keep what is typed, let the shortcut through.
      if (text.trim() !== "") commitText(text);
    } else if ((e.key === "Enter" || e.key === "Tab") && text.trim() !== "") {
      e.preventDefault();
      commitText(text);
    } else if (e.key === "Backspace" && text === "" && list.length > 0) {
      set(list.slice(0, -1));
    }
  }

  function onpaste(e: ClipboardEvent) {
    const pasted = e.clipboardData?.getData("text") ?? "";
    if (/[,;\n]/.test(pasted)) {
      e.preventDefault();
      commitText(`${text}${pasted.replace(/\n/g, ",")}`);
    }
  }

  function onblur() {
    selected = null;
    // Text left in the input is kept, not lost.
    if (text.trim() !== "") commitText(text);
    else if (!editing) close();
  }

  // ---- Editing a chip as text (`cmp-rcpt-edit`) ----

  async function startEdit(index: number) {
    const r = list[index];
    if (!r) return;
    selected = null;
    close();
    editing = { index, text: recipientText(r) };
    await tick();
    if (!editInput) return;
    editInput.focus();
    // The address is chosen, so a typo in it is one keystroke away.
    const open = editInput.value.lastIndexOf("<");
    if (open !== -1) editInput.setSelectionRange(open + 1, editInput.value.length - 1);
    else editInput.select();
  }

  function commitEdit() {
    const e = editing;
    if (!e) return;
    editing = null;
    close();
    const parsed = parseRecipients(e.text);
    const rest = withoutIndex(list, e.index);
    const have = new Set(rest.map((r) => r.email.toLowerCase()));
    const fresh = parsed.filter((r, i) => parsed.findIndex((o) => o.email.toLowerCase() === r.email.toLowerCase()) === i && !have.has(r.email.toLowerCase()));
    set([...rest.slice(0, e.index), ...fresh, ...rest.slice(e.index)]);
    selected = fresh.length > 0 ? e.index : null;
  }

  function cancelEdit() {
    editing = null;
    close();
    void tick().then(() => input?.focus());
  }

  function editKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (open) close();
      else cancelEdit();
    } else if (suggestionKey(e)) {
      return;
    } else if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      commitEdit();
      input?.focus();
    }
  }

  function editInputEvent() {
    void ask();
  }

  function editBlur() {
    if (editing) commitEdit();
  }

  // ---- Dragging a chip (`cmp-rcpt-drag`), with pointer events ----

  let press: { index: number; x: number; y: number; el: HTMLElement; ghost: HTMLElement | null; offX: number; offY: number } | null = null;
  let target: { box: Box; at: number } | null = null;

  function chipDown(e: PointerEvent, index: number) {
    if (e.button !== 0 || (e.target as Element).closest(".chip-x")) return;
    const el = e.currentTarget as HTMLElement;
    const r = el.getBoundingClientRect();
    press = { index, x: e.clientX, y: e.clientY, el, ghost: null, offX: e.clientX - r.left, offY: e.clientY - r.top };
    selected = index;
    el.setPointerCapture(e.pointerId);
  }

  function chipMove(e: PointerEvent) {
    if (!press) return;
    if (!press.ghost) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < 4) return;
      const ghost = press.el.cloneNode(true) as HTMLElement;
      const r = press.el.getBoundingClientRect();
      Object.assign(ghost.style, {
        position: "fixed",
        zIndex: "1000",
        pointerEvents: "none",
        width: `${r.width}px`,
        margin: "0",
        boxShadow: "var(--shadow-2)",
        opacity: "0.95",
      });
      document.body.append(ghost);
      press.ghost = ghost;
      dragFrom = press.index;
      selected = null;
    }
    press.ghost.style.left = `${e.clientX - press.offX}px`;
    press.ghost.style.top = `${e.clientY - press.offY}px`;
    press.ghost.style.cursor = e.altKey ? "copy" : "grabbing";
    const hit = boxAt(group, e.clientX, e.clientY);
    for (const b of BOXES) if (b !== hit?.box) fieldOf(group, b)?.hot(null);
    if (hit) {
      const at = dropIndex(hit.el, e.clientX, e.clientY);
      target = { box: hit.box, at };
      fieldOf(group, hit.box)?.hot(at);
    } else {
      target = null;
    }
  }

  function endDrag(e: PointerEvent | null) {
    const p = press;
    press = null;
    if (!p) return;
    if (p.el.hasPointerCapture(e?.pointerId ?? -1)) p.el.releasePointerCapture(e?.pointerId ?? -1);
    if (!p.ghost) return; // a click: the chip stays chosen
    p.ghost.remove();
    dragFrom = null;
    for (const b of BOXES) fieldOf(group, b)?.hot(null);
    const drop = target;
    target = null;
    if (e && drop) void moveChip(p.index, drop.box, e.altKey, drop.at);
  }

  /** Moves (or copies) a chip of this field into a field of the composer; a hidden Cc or Bcc is shown first. */
  async function moveChip(index: number, to: Box, copy: boolean, at = Number.MAX_SAFE_INTEGER) {
    if (!fieldOf(group, to)) {
      onwantcopies?.();
      await tick();
    }
    if (!fieldOf(group, to)) return;
    const boxes = {} as Boxes;
    for (const b of BOXES) boxes[b] = fieldOf(group, b)?.list() ?? [];
    const next = moveRecipient(boxes, box, index, to, at, copy);
    for (const b of BOXES) {
      const h = fieldOf(group, b);
      if (h && next[b] !== boxes[b]) h.set(next[b]);
    }
    selected = null;
  }

  // ---- The chip menu (`cmp-rcpt-menu`) ----

  async function openMenuAt(index: number, at?: { x: number; y: number }) {
    const r = list[index];
    if (!r) return;
    let contact: number | null | undefined;
    if (oncontact && r.valid) {
      try {
        contact = (await bridge.findContact(accountId, r.email))?.id ?? null;
      } catch {
        contact = undefined;
      }
    }
    const el = fieldEl?.querySelectorAll<HTMLElement>("[data-chip]")[index];
    const rect = el?.getBoundingClientRect();
    selected = index;
    menu = { x: at?.x ?? rect?.left ?? 0, y: at?.y ?? (rect?.bottom ?? 0), index, contact };
  }

  function chipMenu(e: MouseEvent, index: number) {
    e.preventDefault();
    void openMenuAt(index, { x: e.clientX, y: e.clientY });
  }

  const BOX_NAME: Record<Box, string> = { to: "To", cc: "Cc", bcc: "Bcc" };

  function menuItems(index: number, contact: number | null | undefined): MenuItem[] {
    const r = list[index];
    if (!r) return [];
    const items: MenuItem[] = [
      { label: "Edit", hint: "↩", onselect: () => void startEdit(index) },
      { label: "Copy", hint: "⌘C", onselect: () => copyChip(index) },
      { label: "Remove", hint: "⌫", onselect: () => remove(index) },
    ];
    BOXES.filter((b) => b !== box).forEach((b, i) =>
      items.push({ label: `Move to ${BOX_NAME[b]}`, separator: i === 0, onselect: () => void moveChip(index, b, false) }),
    );
    if (oncontact && r.valid && contact !== undefined) {
      items.push({
        label: contact === null ? "Add to contacts" : "Open contact",
        separator: true,
        onselect: () => oncontact(r.name, r.email, contact),
      });
    }
    if (oncheck) items.push({ label: "Check names", separator: !(oncontact && r.valid && contact !== undefined), onselect: () => oncheck() });
    return items;
  }

  function closeMenu() {
    menu = null;
    void tick().then(() => input?.focus());
  }

  const sections: { kind: Suggestion["kind"]; title: string }[] = [
    { kind: "contact", title: "Contacts" },
    { kind: "group", title: "Groups" },
    { kind: "directory", title: "Directory" },
    { kind: "list", title: "Distribution lists" },
    { kind: "recent", title: "Recent" },
  ];
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
<div
  class="field"
  class:hot={hotAt !== null}
  role="group"
  aria-label={label}
  data-rcpt-group={group}
  data-rcpt-box={box}
  bind:this={fieldEl}
  onclick={(e) => {
    if (e.target === fieldEl) {
      selected = null;
      input?.focus();
    }
  }}
>
  {#each list as r, i (i + r.email)}
    {#if hotAt === i}<span class="ins" aria-hidden="true"></span>{/if}
    {#if editing?.index === i}
      <input
        class="chip-edit"
        aria-label="Edit {r.name ?? r.email}"
        bind:this={editInput}
        bind:value={editing.text}
        oninput={editInputEvent}
        onkeydown={editKeydown}
        onblur={editBlur}
        autocomplete="off"
        spellcheck="false"
        size={Math.max(12, editing.text.length)}
      />
    {:else}
      {@const outside = r.valid && external?.(r.email) === true}
      <span
        class="chip"
        class:invalid={!r.valid && !isUnresolved(r)}
        class:unresolved={isUnresolved(r)}
        class:selected={selected === i}
        class:ghost={dragFrom === i}
        class:ext={outside}
        data-chip
        role="button"
        tabindex="-1"
        aria-pressed={selected === i}
        title={outside ? `${r.email} is outside your organization` : r.valid ? r.email : isUnresolved(r) ? `${r.email} is not an address yet; it is checked when you send` : `${r.email} is not an email address`}
        onpointerdown={(e) => chipDown(e, i)}
        onpointermove={chipMove}
        onpointerup={(e) => endDrag(e)}
        onpointercancel={() => endDrag(null)}
        onmousedown={(e) => e.preventDefault()}
        ondblclick={() => void startEdit(i)}
        oncontextmenu={(e) => chipMenu(e, i)}
      >
        <span class="avatar tint-{senderTint(r)}" aria-hidden="true">{initials(r)}</span>
        <span class="chip-name">{r.name ?? r.email}</span>
        {#if outside}<span class="globe" aria-hidden="true"><Icon name="globe" /></span>{/if}
        {#if note?.(r.email)}<small class="chip-note">{note(r.email)}</small>{/if}
        <button
          type="button"
          class="chip-x"
          aria-label="Remove {r.name ?? r.email}"
          tabindex="-1"
          onmousedown={(e) => e.preventDefault()}
          onclick={() => remove(i)}>×</button
        >
      </span>
    {/if}
  {/each}
  {#if hotAt !== null && hotAt >= list.length}<span class="ins" aria-hidden="true"></span>{/if}
  <input
    {id}
    aria-label={label}
    bind:this={input}
    bind:value={text}
    {oninput}
    onkeydown={keydown}
    {onpaste}
    {onblur}
    role="combobox"
    aria-expanded={open}
    aria-controls={open ? `${id}-list` : undefined}
    aria-autocomplete="list"
    aria-activedescendant={open ? `${id}-opt-${active}` : undefined}
    autocomplete="off"
    spellcheck="false"
    placeholder={list.length === 0 ? placeholder : undefined}
  />
  {#if open}
    <ul class="list" id="{id}-list" role="listbox" aria-label="{label} suggestions">
      {#each sections as sec (sec.kind)}
        {@const items = suggestions.map((s, index) => ({ s, index })).filter((x) => x.s.kind === sec.kind)}
        {#if items.length > 0}
          <li class="section" role="presentation">{sec.title}</li>
          {#each items as { s, index } (s.kind + s.email + index)}
            <li
              id="{id}-opt-{index}"
              role="option"
              aria-selected={index === active}
              class:active={index === active}
              onmousedown={(e) => {
                e.preventDefault();
                choose(s);
              }}
              onmousemove={() => (active = index)}
            >
              <span class="avatar small tint-{senderTint({ name: s.name, email: s.email || (s.name ?? '') })}" aria-hidden="true"
                >{initials({ name: s.name, email: s.email })}</span
              >
              <span class="lines">
                <span class="primary-line">{s.name ?? s.email}</span>
                <span class="secondary-line"
                  >{s.kind === "group" ? (s.detail ?? "") : [s.name ? s.email : null, s.detail].filter(Boolean).join(" · ")}</span
                >
              </span>
              {#if s.kind === "recent"}
                <button
                  type="button"
                  class="row-x"
                  aria-label="Remove {s.name ?? s.email} from suggestions"
                  title="Remove from suggestions"
                  tabindex="-1"
                  onmousedown={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                  }}
                  onclick={(e) => {
                    e.stopPropagation();
                    void dismiss(s);
                  }}><Icon name="close" /></button
                >
              {/if}
            </li>
          {/each}
        {/if}
      {/each}
    </ul>
  {/if}
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} label="Recipient" items={menuItems(menu.index, menu.contact)} onclose={closeMenu} />
{/if}

<style>
  .field {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    box-sizing: border-box;
    min-height: 36px;
    padding: 2px 0;
    background: transparent;
  }
  .field:focus-within {
    box-shadow: inset 0 -2px 0 var(--accent);
  }
  input {
    flex: 1 1 8rem;
    min-width: 6rem;
    min-height: 24px;
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
  }
  input:focus-visible {
    outline: 0;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    max-width: 100%;
    padding: 1px var(--space-2) 1px 2px;
    border-radius: var(--radius-full);
    background: var(--surface-sunken);
    font-size: var(--text-md);
  }
  .chip.invalid {
    outline: 1px solid var(--danger);
    background: var(--danger-soft);
    color: var(--danger);
  }
  .chip-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
    font-size: var(--text-lg);
    line-height: 1;
  }
  .avatar {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-full);
    font-size: 9px;
    font-weight: var(--weight-strong);
  }
  .avatar.small {
    width: 26px;
    height: 26px;
    font-size: var(--text-xs);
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
  .list {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    z-index: 10;
    box-sizing: border-box;
    width: min(28rem, 100%);
    margin: 0;
    padding: var(--space-2);
    list-style: none;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
  }
  .section {
    padding: var(--space-3) var(--space-3) var(--space-2);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  [role="option"] {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    cursor: default;
  }
  [role="option"].active {
    background: var(--accent);
    color: var(--accent-text);
  }
  [role="option"].active .secondary-line {
    color: var(--accent-text);
    opacity: 0.85;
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
  .field.hot {
    background: var(--accent-soft);
  }
  .ins {
    align-self: stretch;
    flex: 0 0 2px;
    width: 2px;
    border-radius: 1px;
    background: var(--accent);
  }
  .chip {
    user-select: none;
    -webkit-user-select: none;
    cursor: default;
  }
  .chip.selected {
    outline: 2px solid var(--accent);
    outline-offset: 0;
  }
  .chip.ghost {
    opacity: 0.4;
  }
  .chip.unresolved {
    background: transparent;
    border-radius: 0;
    text-decoration: underline dashed var(--danger);
    text-underline-offset: 3px;
  }
  .chip.ext {
    outline: 1px solid var(--sun-line);
  }
  .chip.ext.selected {
    outline: 2px solid var(--accent);
  }
  .globe {
    display: inline-flex;
    width: 14px;
    height: 14px;
    color: var(--sun-text);
  }
  .chip-edit {
    flex: 0 1 auto;
    min-width: 8rem;
    max-width: 100%;
    padding: 1px var(--space-3);
    border: 1px solid var(--accent);
    border-radius: var(--radius-full);
    background: var(--surface);
    font-size: var(--text-md);
  }
  .row-x {
    display: none;
    margin-left: auto;
    flex-shrink: 0;
    width: 22px;
    min-height: 0;
    height: 22px;
    padding: 3px;
    border: 0;
    border-radius: var(--radius-full);
    background: transparent;
    box-shadow: none;
    color: inherit;
  }
  [role="option"]:hover .row-x,
  [role="option"].active .row-x {
    display: inline-flex;
  }
  .row-x:hover {
    background: color-mix(in srgb, currentColor 18%, transparent);
  }
  .chip-note {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
</style>
