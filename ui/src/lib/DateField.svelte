<script lang="ts">
  import { tick } from "svelte";
  import MiniMonth from "../calendar/MiniMonth.svelte";
  import Icon from "./Icon.svelte";
  import { dateExample, dateOf, formatDate, isoDate, parseDate, shiftDate } from "./dateInput";

  /**
   * The design system's date field (ux-08): a text field that reads typed
   * dates and shows the value in the user's locale, with the calendar's mini
   * month in a popover. One Tab stop. The value is `YYYY-MM-DD`, as the
   * native date input gave. See "Date and time fields" in
   * docs/06-design-system.md.
   */
  let {
    value = $bindable(""),
    label,
    min = "",
    required = false,
    disabled = false,
    compact = false,
    onchange,
  }: {
    value?: string;
    /** The field's accessible name, for example "Start date". */
    label: string;
    /** The first allowed day, `YYYY-MM-DD`. */
    min?: string;
    required?: boolean;
    disabled?: boolean;
    /** The search filter row's smaller field. */
    compact?: boolean;
    /** After the user changed the value. */
    onchange?: (value: string) => void;
  } = $props();

  const id = $props.id();
  let input = $state<HTMLInputElement | null>(null);
  let mini = $state<ReturnType<typeof MiniMonth> | null>(null);
  let text = $state("");
  let editing = false;
  let invalid = $state(false);
  let open = $state(false);
  let month = $state(new Date());
  let place = $state({ left: 0, top: 0, up: false });
  const today = () => {
    const d = new Date();
    return new Date(d.getFullYear(), d.getMonth(), d.getDate());
  };

  // The text follows the value while the user is not typing, so a value set
  // by the form (the end moving with the start) shows at once.
  $effect(() => {
    const v = value;
    if (!editing) {
      text = formatDate(v);
      invalid = false;
      input?.setCustomValidity("");
    }
  });

  function reject(message: string) {
    invalid = true;
    input?.setCustomValidity(message);
  }

  function set(next: string) {
    if (min && next < min) {
      reject(`Choose ${formatDate(min)} or later.`);
      return false;
    }
    editing = false;
    invalid = false;
    input?.setCustomValidity("");
    const changed = next !== value;
    value = next;
    text = formatDate(next);
    if (changed) onchange?.(next);
    return true;
  }

  /** Reads what was typed; text that is not a date keeps the old value and marks the field. */
  function commit() {
    if (!editing) return;
    const typed = text.trim();
    if (!typed) {
      editing = false;
      if (required) reject("Enter a date.");
      else set("");
      return;
    }
    if (typed === formatDate(value)) {
      editing = false;
      return;
    }
    const next = parseDate(typed, { base: value });
    if (next === null) reject(`Type a date such as ${dateExample()}.`);
    else set(next);
  }

  async function show() {
    if (disabled) return;
    commit();
    const picked = dateOf(value);
    const start = picked ?? today();
    month = new Date(start.getFullYear(), start.getMonth(), 1);
    if (input) {
      const r = input.getBoundingClientRect();
      const height = 280;
      const up = r.bottom + height > window.innerHeight && r.top > height;
      place = { left: Math.max(8, Math.min(r.left, window.innerWidth - 260)), top: up ? r.top - 4 : r.bottom + 4, up };
    }
    open = true;
    await tick();
    mini?.focus();
  }

  function close(refocus: boolean) {
    open = false;
    if (refocus) input?.focus();
  }

  function keydown(e: KeyboardEvent) {
    if ((e.key === "ArrowDown" && e.altKey) || e.key === "F4") {
      e.preventDefault();
      void show();
      return;
    }
    if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      // The arrow keys also open the next or previous message; here they move the date.
      e.stopPropagation();
      commit();
      if (invalid) return;
      const base = value || isoDate(today());
      set(value ? shiftDate(base, e.key === "ArrowUp" ? -1 : 1) : base);
      return;
    }
    if (e.key === "Enter") commit();
  }

  function popKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    }
  }

  let root = $state<HTMLElement | null>(null);
  function focusout(e: FocusEvent) {
    const next = e.relatedTarget as Node | null;
    if (open && (!next || !root?.contains(next))) open = false;
  }
  function outside(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }
</script>

<svelte:window onpointerdown={outside} />

<span class="date-field" class:compact class:invalid bind:this={root} onfocusout={focusout}>
  <span class="lead" aria-hidden="true"><Icon name="calendar" size={14} /></span>
  <input
    bind:this={input}
    type="text"
    role="combobox"
    aria-label={label}
    aria-haspopup="dialog"
    aria-expanded={open}
    aria-controls={open ? `${id}-pop` : undefined}
    aria-describedby="{id}-hint"
    aria-invalid={invalid || undefined}
    autocomplete="off"
    spellcheck="false"
    {required}
    {disabled}
    value={text}
    oninput={(e) => {
      editing = true;
      text = e.currentTarget.value;
      if (invalid) {
        invalid = false;
        input?.setCustomValidity("");
      }
    }}
    onblur={commit}
    onkeydown={keydown}
  />
  <button
    type="button"
    class="drop"
    tabindex="-1"
    aria-label="Choose {label.toLowerCase()}"
    {disabled}
    onclick={() => (open ? close(true) : void show())}><Icon name="chevronDown" size={12} /></button
  >
  <span class="hint" id="{id}-hint">Type a date such as {dateExample()}, or press Alt+Down Arrow for a calendar.</span>
  {#if open}
    <div
      class="pop"
      tabindex="-1"
      class:up={place.up}
      id="{id}-pop"
      role="dialog"
      aria-label={label}
      style="left:{place.left}px;top:{place.top}px"
      onkeydown={popKeydown}
    >
      <MiniMonth
        bind:this={mini}
        {month}
        shown={dateOf(value) ? [dateOf(value) as Date] : []}
        picked={dateOf(value)}
        today={today()}
        {label}
        onmonth={(m) => (month = m)}
        onpick={(d) => {
          if (set(isoDate(d))) close(true);
        }}
      />
    </div>
  {/if}
</span>

<style>
  .date-field {
    position: relative;
    display: inline-flex;
    align-items: center;
    width: 176px;
    flex: 0 0 auto;
  }
  .date-field.compact {
    width: 156px;
  }
  input {
    width: 100%;
    padding-left: calc(var(--space-3) + 14px + var(--space-2));
    padding-right: calc(var(--space-2) + 20px);
    font-variant-numeric: tabular-nums;
    text-overflow: ellipsis;
  }
  .compact input {
    height: var(--control-h-sm);
    min-height: var(--control-h-sm);
    font-size: var(--text-sm);
  }
  .lead {
    position: absolute;
    left: var(--space-3);
    display: inline-flex;
    color: var(--text-tertiary);
    pointer-events: none;
  }
  .drop {
    position: absolute;
    right: 2px;
    width: 22px;
    min-height: 0;
    height: calc(100% - 4px);
    padding: 0;
    justify-content: center;
    align-items: center;
    border: 0;
    background: transparent;
    box-shadow: none;
    color: var(--text-tertiary);
  }
  .invalid input {
    border-color: var(--danger);
  }
  .hint {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .pop {
    position: fixed;
    z-index: 40;
    width: 252px;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
  }
  .pop.up {
    transform: translateY(-100%);
  }
</style>
