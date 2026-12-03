<script lang="ts">
  import { onMount } from "svelte";

  import type { CoreBridge, Principal, SharePreset, ShareRow } from "../bridge";
  import { PRESETS, presetLabel, shareTitle, type ShareKind } from "./sharing";

  /**
   * The Share dialog (cards p4-16, p4-17): a directory search, a permission
   * level and Add; below, who the folder, calendar or address book is shared
   * with, read from the local store, each with its level and Remove. Every
   * change is queued at once; a row waiting for the server says "Saving…".
   * See "Shared folders, calendars and delegation" in docs/06.
   */
  let {
    bridge,
    kind,
    id,
    accountId,
    name,
    onclose,
  }: {
    bridge: CoreBridge;
    kind: ShareKind;
    /** The folder's or collection's local id. */
    id: number;
    /** The account whose directory is searched. */
    accountId: number;
    name: string;
    onclose: () => void;
  } = $props();

  let rows = $state<ShareRow[]>([]);
  let query = $state("");
  let results = $state<Principal[]>([]);
  let searching = $state(false);
  let picked = $state<Principal | null>(null);
  let level = $state<SharePreset>("reviewer");
  let error = $state<string | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let searchRun = 0;

  async function reload() {
    try {
      rows = kind === "folder" ? await bridge.folderShares(id) : await bridge.collectionShares(id);
    } catch (e) {
      error = message(e);
    }
  }

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  onMount(() => {
    void reload();
    input?.focus();
    return () => clearTimeout(timer);
  });

  function typed() {
    picked = null;
    error = null;
    clearTimeout(timer);
    const text = query.trim();
    if (text.length < 2) {
      results = [];
      searching = false;
      return;
    }
    searching = true;
    timer = setTimeout(() => void search(text), 250);
  }

  async function search(text: string) {
    const run = ++searchRun;
    try {
      const found = await bridge.searchPrincipals(accountId, text);
      if (run !== searchRun) return;
      results = found.filter((p) => !rows.some((r) => r.principalId === p.id));
    } catch (e) {
      if (run !== searchRun) return;
      results = [];
      error = message(e);
    } finally {
      if (run === searchRun) searching = false;
    }
  }

  function pick(p: Principal) {
    picked = p;
    query = p.email ? `${p.name} <${p.email}>` : p.name;
    results = [];
  }

  async function apply(principalId: string, preset: SharePreset | null) {
    error = null;
    try {
      if (kind === "folder") await bridge.shareFolder(id, principalId, preset);
      else await bridge.shareCollection(id, principalId, preset);
      await reload();
    } catch (e) {
      error = message(e);
    }
  }

  async function add(e: SubmitEvent) {
    e.preventDefault();
    if (!picked) return;
    const p = picked;
    picked = null;
    query = "";
    await apply(p.id, level);
  }

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (results.length > 0) results = [];
      else onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog dlg-m" role="dialog" aria-modal="true" aria-labelledby="share-title">
    <h2 id="share-title">{shareTitle(name)}</h2>
    <form class="add" onsubmit={add}>
      <div class="search">
        <label for="share-search" class="visually-hidden">Name or email address</label>
        <input
          id="share-search"
          bind:this={input}
          bind:value={query}
          oninput={typed}
          type="text"
          placeholder="Name or email address"
          autocomplete="off"
          spellcheck="false"
          role="combobox"
          aria-expanded={results.length > 0}
          aria-controls="share-results"
        />
        {#if results.length > 0}
          <ul id="share-results" class="results" role="listbox" aria-label="People">
            {#each results as p (p.id)}
              <li role="option" aria-selected="false">
                <button type="button" onclick={() => pick(p)}>
                  <span>{p.name || p.email}</span>
                  {#if p.email}<span class="muted">{p.email}</span>{/if}
                </button>
              </li>
            {/each}
          </ul>
        {:else if searching}
          <p class="muted hint" aria-live="polite">Searching…</p>
        {/if}
      </div>
      <label for="share-level" class="visually-hidden">Permission</label>
      <select id="share-level" bind:value={level}>
        {#each PRESETS as p (p.value)}
          <option value={p.value}>{p.label} — {p.hint}</option>
        {/each}
      </select>
      <button type="submit" class="primary" disabled={!picked}>Add</button>
    </form>
    {#if error}<p role="alert" class="error">{error}</p>{/if}

    <h3>Shared with</h3>
    {#if rows.length === 0}
      <p class="muted">Not shared with anyone.</p>
    {:else}
      <ul class="rows" aria-label="Shared with">
        {#each rows as r (r.principalId)}
          <li>
            <span class="who">
              <span>{r.name}</span>
              {#if r.email && r.email !== r.name}<span class="muted">{r.email}</span>{/if}
              {#if r.pending}<span class="muted">Saving…</span>{/if}
            </span>
            <select
              aria-label="Permission for {r.name}"
              value={r.preset ?? ""}
              onchange={(e) => {
                const v = e.currentTarget.value;
                if (v) void apply(r.principalId, v as SharePreset);
              }}
            >
              {#if r.preset === null}<option value="">{presetLabel(null)}</option>{/if}
              {#each PRESETS as p (p.value)}
                <option value={p.value}>{p.label}</option>
              {/each}
            </select>
            <button type="button" class="quiet" onclick={() => void apply(r.principalId, null)}>Remove</button>
          </li>
        {/each}
      </ul>
    {/if}
    <div class="buttons">
      <button type="button" onclick={onclose}>Close</button>
    </div>
  </div>
</div>

<style>
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2,
  h3,
  p {
    margin: 0;
  }
  h3 {
    font-size: var(--text-md);
    color: var(--text-secondary);
  }
  .add {
    display: grid;
    grid-template-columns: 1fr auto auto;
    gap: var(--space-2);
    align-items: start;
  }
  .search {
    position: relative;
  }
  .search input {
    width: 100%;
  }
  .results {
    position: absolute;
    z-index: 2;
    left: 0;
    right: 0;
    margin: 2px 0 0;
    padding: var(--space-1) 0;
    list-style: none;
    background: var(--surface);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-md, 6px);
    box-shadow: var(--shadow-popover, 0 4px 16px rgb(0 0 0 / 0.12));
  }
  .results button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    width: 100%;
    padding: var(--space-1) var(--space-3);
    border: 0;
    background: transparent;
    text-align: left;
  }
  .results button:hover,
  .results button:focus-visible {
    background: var(--surface-selected);
  }
  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .rows li {
    display: grid;
    grid-template-columns: 1fr auto auto;
    gap: var(--space-2);
    align-items: center;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .muted {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .hint {
    margin-top: var(--space-1);
  }
  .error {
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }
</style>
