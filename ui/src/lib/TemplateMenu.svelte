<script lang="ts">
  /**
   * The menu that inserts a template or a quick text in the composer (card
   * ux-57, D62): a filter field and the account's items of one kind. Arrow
   * keys move, Enter inserts, Escape closes. It never edits anything; the
   * items are managed in Settings, Templates.
   */
  import { onMount, tick } from "svelte";
  import type { Template } from "../bridge";
  import { filterItems, preview } from "./templates";

  let {
    items,
    kind,
    onpick,
    onclose,
  }: {
    items: Template[];
    kind: Template["kind"];
    onpick: (item: Template) => void;
    onclose: () => void;
  } = $props();

  let query = $state("");
  let active = $state(0);
  let input: HTMLInputElement | undefined = $state();
  let list: HTMLUListElement | undefined = $state();

  const shown = $derived(filterItems(items.filter((t) => t.kind === kind), query));
  const title = $derived(kind === "template" ? "Insert template" : "Quick text");
  const empty = $derived(
    items.some((t) => t.kind === kind)
      ? "Nothing matches."
      : kind === "template"
        ? "No templates yet. Add one in Settings, Templates, or save this message as one."
        : "No quick text yet. Add some in Settings, Templates.",
  );

  onMount(() => void tick().then(() => input?.focus()));

  $effect(() => {
    void query;
    active = 0;
  });

  function move(by: number) {
    if (shown.length === 0) return;
    active = (active + by + shown.length) % shown.length;
    void tick().then(() => list?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" }));
  }

  function keydown(event: KeyboardEvent) {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      move(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      move(-1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const item = shown[active];
      if (item) onpick(item);
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onmousedown={(e) => {
  if (!(e.target instanceof Element) || !e.target.closest(".template-menu")) onclose();
}} />

<div class="template-menu" role="dialog" aria-label={title} data-testid="template-menu">
  <input
    bind:this={input}
    bind:value={query}
    class="filter"
    type="search"
    placeholder={kind === "template" ? "Find a template" : "Find a quick text"}
    aria-label={title}
    aria-controls="template-menu-list"
    onkeydown={keydown}
  />
  {#if shown.length === 0}
    <p class="empty">{empty}</p>
  {:else}
    <ul id="template-menu-list" role="listbox" aria-label={title} bind:this={list}>
      {#each shown as item, index (item.id)}
        <li role="presentation">
          <button
            type="button"
            role="option"
            aria-selected={index === active}
            class:active={index === active}
            data-index={index}
            onmousemove={() => (active = index)}
            onclick={() => onpick(item)}
          >
            <span class="name">{item.name}{#if item.trigger}<kbd>{item.trigger}</kbd>{/if}</span>
            <span class="line">{item.kind === "template" && item.subject ? item.subject : preview(item.html, 60)}</span>
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .template-menu {
    position: absolute;
    top: 100%;
    left: 0;
    z-index: 6;
    margin-top: var(--space-1);
    width: 18rem;
    max-width: 90vw;
    padding: var(--space-2);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    text-align: left;
  }
  .filter {
    width: 100%;
    box-sizing: border-box;
  }
  ul {
    list-style: none;
    margin: var(--space-2) 0 0;
    padding: 0;
    max-height: 14rem;
    overflow: auto;
  }
  button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    width: 100%;
    padding: var(--space-2);
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    text-align: left;
  }
  button.active {
    background: var(--accent-soft);
  }
  .name {
    display: flex;
    gap: var(--space-2);
    align-items: baseline;
    font-weight: 600;
  }
  .name kbd {
    font-size: var(--text-xs);
    font-weight: 400;
    color: var(--text-tertiary);
  }
  .line {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .empty {
    margin: var(--space-2) 0 0;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
</style>
