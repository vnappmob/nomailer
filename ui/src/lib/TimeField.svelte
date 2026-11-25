<script lang="ts">
  import { tick } from "svelte";
  import Icon from "./Icon.svelte";
  import { formatTime, nearestSuggestion, parseTime, timeSuggestions } from "./dateInput";

  /**
   * The design system's time field (ux-08): a text field that reads typed
   * times and shows the value on the locale's clock, with times every 15
   * minutes in a list (the ARIA combobox pattern). One Tab stop. The value is
   * `HH:MM`, as the native time input gave. See "Date and time fields" in
   * docs/06-design-system.md.
   */
  let {
    value = $bindable(""),
    label,
    required = false,
    disabled = false,
    onchange,
  }: {
    value?: string;
    /** The field's accessible name, for example "Start time". */
    label: string;
    required?: boolean;
    disabled?: boolean;
    /** After the user changed the value. */
    onchange?: (value: string) => void;
  } = $props();

  const id = $props.id();
  const options = timeSuggestions(15);
  let input = $state<HTMLInputElement | null>(null);
  let list = $state<HTMLElement | null>(null);
  let text = $state("");
  let editing = false;
  let invalid = $state(false);
  let open = $state(false);
  let active = $state(-1);
  let place = $state({ left: 0, top: 0, up: false });

  $effect(() => {
    const v = value;
    if (!editing) {
      text = formatTime(v);
      invalid = false;
      input?.setCustomValidity("");
    }
  });

  function set(next: string) {
    editing = false;
    invalid = false;
    input?.setCustomValidity("");
    const changed = next !== value;
    value = next;
    text = formatTime(next);
    if (changed) onchange?.(next);
  }

  function commit() {
    if (!editing) return;
    const typed = text.trim();
    if (!typed) {
      editing = false;
      if (required) {
        invalid = true;
        input?.setCustomValidity("Enter a time.");
      } else set("");
      return;
    }
    if (typed === formatTime(value)) {
      editing = false;
      return;
    }
    const next = parseTime(typed);
    if (next === null) {
      invalid = true;
      input?.setCustomValidity(`Type a time such as ${formatTime("08:30")}.`);
    } else set(next);
  }

  async function show(move = 0) {
    if (disabled) return;
    commit();
    const current = nearestSuggestion(value, options);
    if (!open) {
      if (input) {
        const r = input.getBoundingClientRect();
        const height = 224;
        const up = r.bottom + height > window.innerHeight && r.top > height;
        place = { left: r.left, top: up ? r.top - 4 : r.bottom + 4, up };
      }
      active = current;
      open = true;
      await tick();
      // The current time sits near the top of the list, as in Outlook.
      const row = list?.querySelector<HTMLElement>(`[data-index="${active}"]`);
      if (list && row) list.scrollTop = Math.max(0, row.offsetTop - row.offsetHeight * 2);
      return;
    }
    active = Math.max(0, Math.min(options.length - 1, active + move));
    await tick();
    list?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }

  function choose(i: number) {
    const v = options[i];
    if (v !== undefined) set(v);
    open = false;
    input?.focus();
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (e.metaKey || e.ctrlKey) return;
      e.preventDefault();
      // The arrow keys also open the next or previous message; here they move in the list.
      e.stopPropagation();
      void show(open && !e.altKey ? (e.key === "ArrowDown" ? 1 : -1) : 0);
      return;
    }
    if (e.key === "F4") {
      e.preventDefault();
      if (open) open = false;
      else void show();
      return;
    }
    if (!open) {
      if (e.key === "Enter") commit();
      return;
    }
    if (e.key === "PageDown" || e.key === "PageUp") {
      e.preventDefault();
      void show(e.key === "PageDown" ? 4 : -4);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (editing) {
        open = false;
        commit();
      } else choose(active);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      open = false;
    } else if (e.key === "Tab") {
      open = false;
    }
  }

  let root = $state<HTMLElement | null>(null);
  function outside(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }
</script>

<svelte:window onpointerdown={outside} />

<span class="time-field" class:invalid bind:this={root}>
  <input
    bind:this={input}
    type="text"
    role="combobox"
    aria-label={label}
    aria-haspopup="listbox"
    aria-autocomplete="none"
    aria-expanded={open}
    aria-controls={open ? `${id}-list` : undefined}
    aria-activedescendant={open && active >= 0 ? `${id}-o${active}` : undefined}
    aria-describedby="{id}-hint"
    aria-invalid={invalid || undefined}
    autocomplete="off"
    spellcheck="false"
    inputmode="text"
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
    onblur={() => {
      open = false;
      commit();
    }}
    onkeydown={keydown}
  />
  <button
    type="button"
    class="drop"
    tabindex="-1"
    aria-label="Choose {label.toLowerCase()}"
    {disabled}
    onpointerdown={(e) => e.preventDefault()}
    onclick={() => {
      input?.focus();
      if (open) open = false;
      else void show();
    }}><Icon name="chevronDown" size={12} /></button
  >
  <span class="hint" id="{id}-hint">Type a time such as {formatTime("08:30")}, or press Down Arrow for a list.</span>
  {#if open}
    <ul
      class="list"
      class:up={place.up}
      id="{id}-list"
      role="listbox"
      aria-label={label}
      bind:this={list}
      style="left:{place.left}px;top:{place.top}px"
    >
      {#each options as o, i (o)}
        <!-- The keyboard stays on the combobox field, which moves through the
             options with aria-activedescendant (the ARIA combobox pattern). -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          id="{id}-o{i}"
          role="option"
          data-index={i}
          aria-selected={o === value}
          class:active={i === active}
          onpointerdown={(e) => e.preventDefault()}
          onclick={() => choose(i)}
        >
          {formatTime(o)}
        </li>
      {/each}
    </ul>
  {/if}
</span>

<style>
  .time-field {
    position: relative;
    display: inline-flex;
    align-items: center;
    width: 92px;
    flex: 0 0 auto;
  }
  input {
    width: 100%;
    padding-right: calc(var(--space-2) + 20px);
    font-variant-numeric: tabular-nums;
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
  .list {
    position: fixed;
    z-index: 40;
    box-sizing: border-box;
    width: 112px;
    max-height: 224px;
    overflow: auto;
    overscroll-behavior: contain;
    margin: 0;
    padding: var(--space-1);
    list-style: none;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    font-variant-numeric: tabular-nums;
  }
  .list.up {
    transform: translateY(-100%);
  }
  li {
    padding: 0 var(--space-3);
    line-height: 26px;
    border-radius: var(--radius-sm);
    font-size: var(--text-md);
    color: var(--text);
    cursor: default;
  }
  li:hover {
    background: var(--surface-hover);
  }
  li[aria-selected="true"] {
    font-weight: var(--weight-strong);
  }
  li.active {
    background: var(--surface-selected);
  }
</style>
