<script lang="ts">
  import type { RefusedCreate } from "../bridge";
  import Icon from "./Icon.svelte";
  import { refusedText, type EmptyAction, type EmptyBlock } from "./davEmpty";

  /**
   * The block under the group of an account without calendars or address
   * books in the app (card ux-80; approved screens cal-dav-empty,
   * contacts-dav-empty, cal-dav-sync-error): the empty state with Create,
   * the error of the last refresh with its actions, or "Checking <host>…".
   * Refused creates follow as red lines with Try again.
   */
  let {
    block,
    accountId,
    label,
    onaction,
    onretry,
  }: {
    block: EmptyBlock;
    accountId: number;
    /** The accessible name: "Personal: no calendars on <host>". */
    label: string;
    onaction: (action: EmptyAction) => void;
    onretry: (r: RefusedCreate) => void;
  } = $props();
  const descId = `dav-empty-${Math.random().toString(36).slice(2, 8)}`;
</script>

<div class="ve-blk" role="group" aria-label={label} data-dav-empty={accountId} data-tone={block.tone}>
  {#if block.tone === "checking"}
    <p class="busy"><span class="spin-icon"><Icon name="sync" size={12} /></span>{block.text}</p>
  {:else if block.tone === "error"}
    <div role="alert">
      <p class="err"><Icon name="info" size={13} /><span>{block.text}</span></p>
    </div>
  {/if}
  {#if block.tone === "plain"}
    <!-- Card ux-113: the sentence is the row's tooltip and description, not a line of the list. -->
    {#each block.actions as a (a.action)}
      <button
        class="add"
        data-empty-action={a.action}
        title={block.text}
        aria-describedby="{descId}-{accountId}"
        onclick={() => onaction(a.action)}><Icon name="plus" size={13} />{a.label}</button
      >
    {/each}
    <span id="{descId}-{accountId}" class="sr">{block.text}</span>
  {:else if block.actions.length > 0}
    <div class="acts">
      {#each block.actions as a (a.action)}
        <button class="act" data-empty-action={a.action} onclick={() => onaction(a.action)}>{a.label}</button>
      {/each}
    </div>
  {/if}
  {#each block.refused as r (r.operationId)}
    <p class="err" data-refused-create={r.operationId}><Icon name="info" size={13} /><span>{refusedText(r)}</span></p>
    <div class="acts">
      <button class="act" data-retry-create={r.operationId} onclick={() => onretry(r)}>Try again</button>
    </div>
  {/each}
</div>

<style>
  .ve-blk {
    display: grid;
    gap: 2px;
    padding: 2px 8px 6px 30px;
  }
  p {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-secondary);
    line-height: 1.4;
  }
  /* One row in the place of a collection: 30 px, accent text, a plus (card ux-113). */
  .add {
    display: flex;
    align-items: center;
    gap: 10px;
    width: calc(100% + 30px);
    height: 30px;
    min-height: 0;
    margin: 0 0 0 -30px;
    padding: 0 6px 0 3px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    font-size: var(--text-md);
    font-weight: 550;
    color: var(--accent);
    cursor: pointer;
    text-align: left;
  }
  .add:hover {
    background: var(--surface-hover);
  }
  .add:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .err {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    color: var(--danger);
  }
  .err :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .busy {
    display: flex;
    gap: 6px;
    align-items: center;
    color: var(--text-tertiary);
  }
  .acts {
    display: flex;
    gap: 4px;
    flex-wrap: wrap;
  }
  .act {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    min-height: 0;
    white-space: nowrap;
    margin-left: -6px;
    padding: 0 6px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--accent);
    cursor: pointer;
  }
  .act:hover {
    background: var(--surface-hover);
  }
  .act:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 1px;
  }
  .spin-icon {
    display: inline-flex;
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin-icon {
      animation: none;
    }
  }
</style>
