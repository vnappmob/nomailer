<script lang="ts">
  import type { CoreBridge, Suggestion } from "../bridge";
  import { initials, senderTint } from "./format";
  import {
    addRecipients,
    formatRecipients,
    fromAddress,
    parseRecipients,
    validEmail,
    type Recipient,
  } from "./recipients";

  /**
   * A recipient field: the addresses of the draft's text as chips, and an
   * input at the end with suggestions from contacts and recent senders. The
   * suggestions are read from the local store, so the field works offline.
   * The value stays the text the draft stores ("Name <address>, ...").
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
  } = $props();

  const list = $derived(parseRecipients(value));
  let text = $state("");
  let suggestions = $state<Suggestion[]>([]);
  let active = $state(0);
  let open = $state(false);
  let asked = 0;
  let input: HTMLInputElement | undefined = $state();

  function set(next: Recipient[]) {
    value = formatRecipients(next);
    onchange();
  }

  function remove(index: number) {
    set(list.filter((_, i) => i !== index));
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
    const q = text.trim();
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
    const add: Recipient[] =
      s.kind === "group"
        ? s.members.map(fromAddress)
        : [{ name: s.name, email: s.email, valid: validEmail(s.email) }];
    set(addRecipients(list, add));
    text = "";
    close();
    input?.focus();
  }

  function oninput() {
    // A comma or semicolon ends an entry, as when pasting a list.
    if (/[,;]\s*$/.test(text)) {
      commitText(text);
      return;
    }
    void ask();
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!open) return;
      e.preventDefault();
      const n = suggestions.length;
      active = (active + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
    } else if ((e.key === "Enter" || e.key === "Tab") && (e.metaKey || e.ctrlKey)) {
      // Send shortcut: keep what is typed, let the shortcut through.
      if (text.trim() !== "") commitText(text);
    } else if (e.key === "Enter" || e.key === "Tab") {
      const s = open ? suggestions[active] : undefined;
      if (s) {
        e.preventDefault();
        choose(s);
      } else if (text.trim() !== "") {
        e.preventDefault();
        commitText(text);
      }
    } else if (e.key === "Escape" && open) {
      e.preventDefault();
      e.stopPropagation();
      close();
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
    // Text left in the input is kept, not lost.
    if (text.trim() !== "") commitText(text);
    else close();
  }

  const sections: { kind: Suggestion["kind"]; title: string }[] = [
    { kind: "contact", title: "Contacts" },
    { kind: "group", title: "Groups" },
    { kind: "directory", title: "Directory" },
    { kind: "list", title: "Distribution lists" },
    { kind: "recent", title: "Recent" },
  ];
</script>

<div class="field" role="group" aria-label={label}>
  {#each list as r, i (i + r.email)}
    <span class="chip" class:invalid={!r.valid} title={r.valid ? r.email : `${r.email} is not an email address`}>
      <span class="avatar tint-{senderTint(r)}" aria-hidden="true">{initials(r)}</span>
      <span class="chip-name">{r.name ?? r.email}</span>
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
  {/each}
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
          {#each items as { s, index } (index)}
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
            </li>
          {/each}
        {/if}
      {/each}
    </ul>
  {/if}
</div>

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
  .chip-note {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
</style>
