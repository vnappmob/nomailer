<script lang="ts">
  import type { ContactHit, EventHit, PimSearchResults } from "../bridge";
  import Icon from "./Icon.svelte";
  import { anyHits, contactDetail, eventDetail, moreNote } from "./pimSearch";

  /**
   * The results of the shared search that are not mail: events and contacts
   * (card p3-new-01). It opens under the search field of the title bar.
   * `scope` is the open module; outside Mail the panel also offers to search
   * mail for the same words.
   */
  let {
    results,
    text,
    scope,
    searching,
    onevent,
    oncontact,
    onmail,
  }: {
    results: PimSearchResults;
    text: string;
    scope: "mail" | "calendar" | "contacts";
    searching: boolean;
    onevent: (hit: EventHit) => void;
    oncontact: (hit: ContactHit) => void;
    onmail: () => void;
  } = $props();

  const eventMore = $derived(moreNote(results.events.length, results.eventTotal, "event"));
  const contactMore = $derived(moreNote(results.contacts.length, results.contactTotal, "contact"));
</script>

<!-- Mousedown keeps the field focused while a row is chosen. -->
<div class="panel" role="listbox" tabindex="-1" aria-label="Calendar and contacts results" onmousedown={(e) => e.preventDefault()}>
  {#if scope !== "mail"}
    <button class="row mail" role="option" aria-selected="false" onclick={onmail}>
      <Icon name="search" /><span class="grow">Search mail for “{text}”</span>
    </button>
  {/if}
  {#if results.events.length > 0}
    <p class="head">Events</p>
    {#each results.events as hit (`${hit.eventId}/${hit.recurrenceId ?? ""}`)}
      <button class="row" role="option" aria-selected="false" onclick={() => onevent(hit)}>
        <Icon name="calendar" />
        <span class="grow"><span class="name">{hit.title || "(No title)"}</span><span class="detail">{eventDetail(hit)}</span></span>
      </button>
    {/each}
    {#if eventMore}<p class="more">{eventMore}</p>{/if}
  {/if}
  {#if results.contacts.length > 0}
    <p class="head">Contacts</p>
    {#each results.contacts as hit (hit.id)}
      <button class="row" role="option" aria-selected="false" onclick={() => oncontact(hit)}>
        <Icon name="contacts" />
        <span class="grow"><span class="name">{hit.name}</span>{#if hit.subtitle}<span class="detail">{contactDetail(hit)}</span>{/if}</span>
      </button>
    {/each}
    {#if contactMore}<p class="more">{contactMore}</p>{/if}
  {/if}
  {#if !anyHits(results)}
    <p class="none">{searching ? "Searching…" : "No events or contacts match."}</p>
  {/if}
</div>

<style>
  .panel {
    position: absolute;
    top: calc(100% + var(--space-2));
    left: 0;
    right: 0;
    z-index: 30;
    max-height: min(60vh, 420px);
    overflow-y: auto;
    padding: var(--space-2);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    color: var(--text);
    text-align: left;
  }
  .head {
    margin: var(--space-3) var(--space-3) var(--space-1);
    font-size: var(--text-xs);
    font-weight: 600;
    color: var(--text-secondary);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    padding: var(--space-2) var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: inherit;
    text-align: left;
    font: inherit;
    cursor: pointer;
  }
  /* The title bar positions the icon of its own field; here icons sit in the flow. */
  .panel.panel .row :global(.icon) {
    position: static;
    flex-shrink: 0;
    color: var(--text-tertiary);
  }
  .row:hover,
  .row:focus-visible {
    background: var(--surface-hover);
  }
  .grow {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }
  .mail .grow {
    flex-direction: row;
  }
  .name,
  .detail {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail {
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }
  .more,
  .none {
    margin: var(--space-2) var(--space-3);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
</style>
