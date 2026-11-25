<script lang="ts">
  /**
   * The organization's directory in Contacts (card p4-21): people and
   * distribution lists the server lists, cached in the store, read-only.
   * Rooms and resources are offered by the event editor instead. See
   * "Directory, rooms and event fields" in docs/02-architecture.md and
   * docs/06-design-system.md.
   */
  import type { CoreBridge, Directory, DirectoryEntry } from "../bridge";
  import EmptyState from "./EmptyState.svelte";
  import Icon from "./Icon.svelte";
  import { directoryPeople, kindLabel, updatedText } from "./directory";

  let {
    bridge,
    accountId,
    oncompose,
  }: {
    bridge: CoreBridge;
    accountId: number;
    oncompose: (accountId: number, to: string) => void;
  } = $props();

  let directory = $state<Directory | null>(null);
  let filter = $state("");
  let selected = $state<string | null>(null);
  let refreshing = $state(false);
  let error = $state<string | null>(null);
  let now = $state(Date.now());

  const shown = $derived(directory ? directoryPeople(directory.entries, filter) : []);
  const detail = $derived<DirectoryEntry | null>(shown.find((e) => e.id === selected) ?? null);

  async function load() {
    try {
      directory = await bridge.directoryList(accountId);
      error = null;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  async function refresh() {
    refreshing = true;
    try {
      directory = await bridge.refreshDirectory(accountId);
      error = null;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      refreshing = false;
      now = Date.now();
    }
  }

  $effect(() => {
    void accountId;
    selected = null;
    void load();
  });
</script>

<section class="directory directory-pane" aria-label="Directory">
  <div class="list">
    <div class="bar">
      <span class="muted">
        Read-only.{#if directory?.refreshedAt != null}
          {" "}{updatedText(directory.refreshedAt, now)}{/if}
      </span>
      <button class="quiet" onclick={() => void refresh()} disabled={refreshing}>
        <Icon name="sync" size={12} />
        {refreshing ? "Refreshing…" : "Refresh"}
      </button>
    </div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if directory?.state === "refused"}
      <EmptyState icon="contacts" title="Directory not available" text="Your server does not share its directory." />
    {:else if directory === null || directory.state === "unknown"}
      <EmptyState icon="contacts" title="Directory" text="The directory has not been read yet." />
    {:else if directory.state === "unsupported"}
      <EmptyState icon="contacts" title="Directory not available" text="Your server has no directory." />
    {:else}
      <input class="filter" type="search" bind:value={filter} placeholder="Search the directory" aria-label="Search the directory" />
      {#if shown.length === 0}
        <p class="muted empty">{filter.trim() ? "Nobody matches." : "The directory lists nobody."}</p>
      {:else}
        <ul role="listbox" aria-label="Directory entries">
          {#each shown as e (e.id)}
            <li role="option" aria-selected={selected === e.id}>
              <button class="row" class:active={selected === e.id} onclick={() => (selected = e.id)}>
                <span class="avatar" aria-hidden="true"><Icon name={e.kind === "group" ? "contacts" : "user"} size={14} /></span>
                <span class="name">{e.name || e.email}</span>
                <span class="sub">{e.kind === "group" ? "Distribution list" : (e.email ?? "")}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  </div>
  <div class="detail">
    {#if detail}
      <header>
        <span class="big" aria-hidden="true"><Icon name={detail.kind === "group" ? "contacts" : "user"} size={26} /></span>
        <div>
          <h2>{detail.name || detail.email}</h2>
          <p class="muted">{kindLabel(detail.kind)} · Directory</p>
        </div>
        {#if detail.email}
          <button class="primary" onclick={() => oncompose(accountId, detail!.email!)}><Icon name="mail" /> New message</button>
        {/if}
      </header>
      <dl>
        {#if detail.email}<dt>Email</dt><dd>{detail.email}</dd>{/if}
        {#if detail.description}<dt>Description</dt><dd>{detail.description}</dd>{/if}
        <dt>Type</dt><dd>{kindLabel(detail.kind)}</dd>
      </dl>
      {#if detail.kind === "group"}
        <p class="muted">The server sends to every member of this list.</p>
      {/if}
    {:else if directory?.state === "listed" && shown.length > 0}
      <p class="muted pick">Choose a person or list to see the details.</p>
    {/if}
  </div>
</section>

<style>
  .directory {
    display: grid;
    grid-template-columns: minmax(240px, 320px) 1fr;
    min-height: 0;
    flex: 1;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3);
    border-right: 1px solid var(--border);
    min-height: 0;
    overflow: auto;
  }
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    font-size: 12px;
  }
  .muted {
    color: var(--text-tertiary);
  }
  .filter {
    width: 100%;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    display: grid;
    grid-template-columns: 24px 1fr;
    gap: 0 var(--space-2);
    width: 100%;
    padding: var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text);
    text-align: left;
  }
  .row.active,
  .row:hover {
    background: var(--surface-sunken);
  }
  .avatar {
    grid-row: span 2;
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--surface-sunken);
    color: var(--text-secondary);
  }
  .sub {
    color: var(--text-tertiary);
    font-size: 12px;
  }
  .detail {
    padding: var(--space-4);
    overflow: auto;
  }
  .detail header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .detail header > div {
    flex: 1;
  }
  .detail h2 {
    margin: 0;
    font-size: 20px;
  }
  .big {
    display: grid;
    place-items: center;
    width: 48px;
    height: 48px;
    border-radius: 50%;
    background: var(--surface-sunken);
    color: var(--text-secondary);
  }
  dl {
    display: grid;
    grid-template-columns: 96px 1fr;
    gap: var(--space-2) var(--space-3);
    margin: var(--space-4) 0;
  }
  dt {
    color: var(--text-secondary);
    font-size: 12px;
  }
  dd {
    margin: 0;
  }
  .empty,
  .pick {
    padding: var(--space-3);
  }
  .error {
    color: var(--danger);
  }
</style>
