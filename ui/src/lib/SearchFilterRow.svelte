<script lang="ts">
  import DateField from "./DateField.svelte";
  import { untrack } from "svelte";
  import type { CategoryDef, Mailbox, SearchFilters } from "../bridge";
  import { mailboxTree } from "./format";
  import Icon from "./Icon.svelte";
  import Segmented from "./Segmented.svelte";
  import type { SearchScope } from "./searchScope";
  import { DATE_PRESETS, dateRange, type DatePreset } from "./searchFilters";

  /**
   * The filter row under the results header (card p2-20): folder, sender,
   * attachments, unread and date, as in Outlook's search tools. Every change
   * calls `onchange` with the complete filters; the row keeps only what the
   * filters cannot hold (the date preset and the typed dates), so the parent
   * remounts it (a `{#key}` block) to reset them.
   */
  let {
    filters,
    mailboxes,
    datePreset = "any",
    onchange,
    onpreset,
    categories = [],
    scope = "account",
    scopes = [],
    onscope,
    folderFilter = true,
  }: {
    /** The search scope (D68) and its choices; no control with fewer than two. */
    scope?: SearchScope;
    scopes?: { value: SearchScope; label: string }[];
    onscope?: (next: SearchScope) => void;
    /** The Folder chip applies (This account); hidden when the scope names the folder or spans accounts. */
    folderFilter?: boolean;
    /** The master list, for the Category filter (card p4-23). */
    categories?: CategoryDef[];
    filters: SearchFilters;
    mailboxes: Mailbox[];
    /** The date choice to start with (a saved search's, card p4-19). */
    datePreset?: DatePreset;
    onchange: (next: SearchFilters) => void;
    /** The date choice changed. */
    onpreset?: (preset: DatePreset) => void;
  } = $props();

  const TEXT_DELAY_MS = 250;

  let preset = $state<DatePreset>(untrack(() => datePreset));
  let customFrom = $state("");
  let customTo = $state("");
  let fromText = $state(untrack(() => filters.from ?? ""));
  let toText = $state(untrack(() => filters.to ?? ""));
  let subjectText = $state(untrack(() => filters.subject ?? ""));
  let textTimer: ReturnType<typeof setTimeout> | undefined;

  const tree = $derived(mailboxTree(mailboxes));
  // The chips show the choice as text; the native select sits over it,
  // transparent, so the chip is as wide as its text (ux-02 F25).
  const folderLabel = $derived(
    filters.mailboxId == null
      ? "Folder: All folders"
      : `Folder: ${mailboxes.find((m) => m.id === filters.mailboxId)?.name ?? "…"}`,
  );
  const dateLabel = $derived(preset === "any" ? "Date" : (DATE_PRESETS.find((p) => p.value === preset)?.label ?? "Date"));

  function change(patch: SearchFilters) {
    onchange({ ...filters, ...patch });
  }

  function applyDates(next: DatePreset) {
    preset = next;
    onpreset?.(next);
    const { after, before } = dateRange(next, new Date(), customFrom, customTo);
    change({ after, before });
  }

  const typed = (text: string) => (text.trim() === "" ? null : text.trim());

  /** The text chips (From, To, Subject) search again once typing pauses. */
  function textInput() {
    clearTimeout(textTimer);
    textTimer = setTimeout(
      () => change({ from: typed(fromText), to: typed(toText), subject: typed(subjectText) }),
      TEXT_DELAY_MS,
    );
  }
</script>

<div class="filters" role="group" aria-label="Search filters">
  {#if scopes.length > 1 && onscope}
    <Segmented value={scope} options={scopes} label="Search in" onchange={onscope} small />
  {/if}
  {#if folderFilter}
    <label class="chip pick" class:on={filters.mailboxId != null}>
      <span aria-hidden="true">{folderLabel}</span><Icon name="chevronDown" size={12} />
      <span class="visually-hidden">Folder</span>
      <select
        value={filters.mailboxId ?? ""}
        onchange={(e) => change({ mailboxId: e.currentTarget.value === "" ? null : Number(e.currentTarget.value) })}
      >
        <option value="">Folder: All folders</option>
        {#each tree as node (node.mailbox.id)}
          <option value={node.mailbox.id}>{" ".repeat(node.depth)}{node.mailbox.name}</option>
        {/each}
      </select>
    </label>
  {/if}
  {#if categories.length > 0}
    <label class="chip pick" class:on={(filters.category ?? null) !== null}>
      <span aria-hidden="true">{filters.category ? `Category: ${filters.category}` : "Category"}</span><Icon name="chevronDown" size={12} />
      <span class="visually-hidden">Category</span>
      <select
        value={filters.category ?? ""}
        onchange={(e) => change({ category: e.currentTarget.value === "" ? null : e.currentTarget.value })}
      >
        <option value="">Any category</option>
        {#each categories as c (c.name)}
          <option value={c.name}>{c.name}</option>
        {/each}
      </select>
    </label>
  {/if}
  <label class="chip text" class:on={(filters.from ?? "") !== ""}>
    <span class="prefix">From</span>
    <input type="text" placeholder="anyone" bind:value={fromText} oninput={textInput} autocomplete="off" spellcheck="false" />
  </label>
  <label class="chip text" class:on={(filters.to ?? "") !== ""}>
    <span class="prefix">To</span>
    <input type="text" placeholder="anyone" bind:value={toText} oninput={textInput} autocomplete="off" spellcheck="false" />
  </label>
  <label class="chip text" class:on={(filters.subject ?? "") !== ""}>
    <span class="prefix">Subject</span>
    <input type="text" placeholder="any" bind:value={subjectText} oninput={textInput} autocomplete="off" spellcheck="false" />
  </label>
  <button
    type="button"
    class="chip"
    class:on={filters.hasAttachment === true}
    aria-pressed={filters.hasAttachment === true}
    onclick={() => change({ hasAttachment: !filters.hasAttachment })}><Icon name="attach" size={12} />Has attachments</button
  >
  <button
    type="button"
    class="chip"
    class:on={filters.unread === true}
    aria-pressed={filters.unread === true}
    onclick={() => change({ unread: !filters.unread })}>Unread</button
  >
  <button
    type="button"
    class="chip"
    class:on={filters.flagged === true}
    aria-pressed={filters.flagged === true}
    onclick={() => change({ flagged: !filters.flagged })}><Icon name="flag" size={12} />Flagged</button
  >
  <label class="chip pick" class:on={preset !== "any"}>
    <span aria-hidden="true">{dateLabel}</span><Icon name="chevronDown" size={12} />
    <span class="visually-hidden">Date</span>
    <select value={preset} onchange={(e) => applyDates(e.currentTarget.value as DatePreset)}>
      {#each DATE_PRESETS as p (p.value)}
        <option value={p.value}>{p.value === "any" ? "Date" : p.label}</option>
      {/each}
    </select>
  </label>
  {#if preset === "custom"}
    <span class="range">
      <DateField compact label="From date" bind:value={customFrom} onchange={() => applyDates("custom")} />
      <span aria-hidden="true">–</span>
      <DateField compact label="To date" bind:value={customTo} onchange={() => applyDates("custom")} />
    </span>
  {/if}
</div>

<style>
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-5) var(--space-4);
    border-bottom: 1px solid var(--line);
  }
  .chip {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    box-sizing: border-box;
    height: var(--control-h-sm);
    min-height: 0;
    padding: 0 var(--space-4);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-full);
    background: var(--surface);
    color: var(--text-secondary);
    font-size: var(--text-sm);
    font-weight: var(--weight-regular);
    white-space: nowrap;
  }
  .chip.on {
    background: var(--accent-soft);
    border-color: transparent;
    color: var(--accent-soft-text);
    font-weight: var(--weight-medium);
  }
  .chip select,
  .chip input {
    border: 0;
    background: none;
    box-shadow: none;
    color: inherit;
    font: inherit;
    height: 100%;
    padding: 0;
    outline-offset: 4px;
  }
  .chip.pick {
    max-width: 14rem;
  }
  .chip.pick > span:first-child {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip.pick select {
    position: absolute;
    inset: 0;
    width: 100%;
    opacity: 0;
    cursor: pointer;
  }
  .chip.pick:focus-within,
  .chip.text:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .chip.text input {
    width: 5.5rem;
    outline: none;
  }
  .prefix {
    color: var(--text-secondary);
  }
  .chip.on .prefix {
    color: inherit;
  }
  .chip.text input::placeholder {
    color: var(--text-tertiary);
  }
  .range {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-tertiary);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
