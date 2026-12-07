<script lang="ts">
  /**
   * The Find bar under the formatting toolbar (card ux-97, D96; screens
   * `cmpx-find` and `cmpx-replace`): not a dialog, so the message stays in
   * view. Enter and Cmd+G go to the next match, Shift with them to the
   * previous one, Escape closes the bar and selects the current match.
   */
  import type { Editor } from "@tiptap/core";
  import { onMount, tick } from "svelte";
  import { endFind, findState, findStep, replaceAll, replaceCurrent, selectedQuery, setFind } from "./findReplace.ts";
  import { matchLabel, type FindOptions } from "./findText.ts";
  import type { IconComponent } from "./types.ts";

  let {
    editor,
    version,
    Icon,
    replace = $bindable(false),
    narrow = false,
    focusReplace = 0,
    onclose,
  }: {
    editor: Editor;
    /** Bumped on every editor transaction, so the count is read again. */
    version: number;
    Icon: IconComponent;
    /** The Replace row is shown. */
    replace?: boolean;
    /** At the composer's narrowest, Whole words is shortened to W. */
    narrow?: boolean;
    /** Changes when Find or Replace is asked for again while the bar is open, to focus its field. */
    focusReplace?: number;
    onclose: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let query = $state(selectedQuery(editor));
  let replacement = $state("");
  let options = $state<FindOptions>({ matchCase: false, wholeWords: false });
  /** "Replaced 5", shown for a moment in place of the count. */
  let note = $state<string | null>(null);
  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  let findField: HTMLInputElement | undefined = $state();
  let replaceField: HTMLInputElement | undefined = $state();

  const found = $derived.by(() => {
    void version;
    const s = findState(editor.state);
    return { index: s.index, total: s.matches.length };
  });
  const label = $derived(note ?? matchLabel(found.index, found.total, query));

  onMount(() => {
    setFind(editor, query, options);
    void focusFields();
    return () => clearTimeout(noteTimer);
  });

  $effect(() => {
    void focusReplace;
    void focusFields();
  });

  async function focusFields() {
    await tick();
    const field = replace && query !== "" ? replaceField : findField;
    field?.focus();
    field?.select();
  }

  function search() {
    note = null;
    setFind(editor, query, options);
  }

  function toggle(key: keyof FindOptions) {
    options = { ...options, [key]: !options[key] };
    search();
  }

  function close() {
    endFind(editor);
    onclose();
  }

  function keys(e: KeyboardEvent, inReplace: boolean) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (inReplace) doReplace();
      else findStep(editor, e.shiftKey ? -1 : 1);
    }
  }

  function doReplace() {
    note = null;
    replaceCurrent(editor, replacement);
  }

  function doReplaceAll() {
    const n = replaceAll(editor, replacement);
    note = n === 1 ? "Replaced 1" : `Replaced ${n}`;
    clearTimeout(noteTimer);
    noteTimer = setTimeout(() => (note = null), 2500);
  }
</script>

<div class="find" role="search" aria-label="Find in message">
  <div class="row">
    <button
      type="button"
      class="twisty"
      title={replace ? "Hide Replace" : "Show Replace"}
      aria-label={replace ? "Hide Replace" : "Show Replace"}
      aria-expanded={replace}
      onclick={() => {
        replace = !replace;
        void focusFields();
      }}><Icon name={replace ? "chevronDown" : "chevronRight"} size={11} /></button
    >
    <label class="field" class:none={query !== "" && found.total === 0}>
      <Icon name="find" size={13} />
      <input
        bind:this={findField}
        bind:value={query}
        aria-label="Find"
        placeholder="Find in message"
        spellcheck="false"
        oninput={search}
        onkeydown={(e) => keys(e, false)}
      />
      <span class="count" aria-live="polite">{label}</span>
    </label>
    <button type="button" class="icon" title="Previous (Shift+Enter)" aria-label="Previous match" disabled={found.total === 0} onclick={() => findStep(editor, -1)}
      ><Icon name="chevronUp" size={13} /></button
    >
    <button type="button" class="icon" title="Next (Enter)" aria-label="Next match" disabled={found.total === 0} onclick={() => findStep(editor, 1)}
      ><Icon name="chevronDown" size={13} /></button
    >
    <button type="button" class="toggle" class:on={options.matchCase} aria-pressed={options.matchCase} title="Match case" aria-label="Match case" onclick={() => toggle("matchCase")}>Aa</button>
    <button type="button" class="toggle" class:on={options.wholeWords} aria-pressed={options.wholeWords} title="Whole words" aria-label="Whole words" onclick={() => toggle("wholeWords")}
      >{narrow ? "W" : "Whole words"}</button
    >
    <span class="fill"></span>
    <button type="button" class="icon" title="Close (Esc)" aria-label="Close Find" onclick={close}><Icon name="close" size={13} /></button>
  </div>
  {#if replace}
    <div class="row">
      <span class="twisty" aria-hidden="true"></span>
      <label class="field">
        <Icon name="replace" size={13} />
        <input bind:this={replaceField} bind:value={replacement} aria-label="Replace with" placeholder="Replace with" spellcheck="false" onkeydown={(e) => keys(e, true)} />
      </label>
      <button type="button" class="small" disabled={found.total === 0} onclick={doReplace}>Replace</button>
      <button type="button" class="small" disabled={found.total === 0} onclick={doReplaceAll}>Replace all</button>
    </div>
  {/if}
</div>

<style>
  .find {
    display: grid;
    gap: 6px;
    padding: 7px 12px 7px 14px;
    border-bottom: 1px solid var(--line);
    background: var(--surface-sunken);
    font-size: var(--text-sm);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .twisty {
    flex: none;
    width: 22px;
    min-height: 26px;
    height: 26px;
    padding: 0;
    display: inline-grid;
    place-items: center;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .field {
    flex: 0 1 260px;
    min-width: 0;
    height: 28px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text-tertiary);
  }
  .field:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--focus) 30%, transparent);
  }
  .field.none {
    border-color: color-mix(in srgb, var(--danger) 55%, var(--line-strong));
  }
  .field input {
    flex: 1;
    min-width: 0;
    height: 24px;
    border: 0;
    padding: 0;
    background: none;
    box-shadow: none;
    outline: none;
    color: var(--text);
    font: inherit;
  }
  .count {
    flex: none;
    margin-left: auto;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .icon {
    flex: none;
    width: 28px;
    min-height: 28px;
    padding: 0;
    display: inline-grid;
    place-items: center;
    border-color: transparent;
    background: transparent;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .icon:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }
  .toggle {
    flex: none;
    min-height: 26px;
    height: 26px;
    padding: 0 7px;
    border: 1px solid var(--line-strong);
    border-radius: 4px;
    background: var(--surface);
    box-shadow: none;
    color: var(--text-secondary);
    font-size: 11px;
    font-weight: 600;
  }
  .toggle.on {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    border-color: var(--accent);
  }
  .small {
    flex: none;
    min-height: 28px;
  }
  .fill {
    flex: 1;
  }
</style>
