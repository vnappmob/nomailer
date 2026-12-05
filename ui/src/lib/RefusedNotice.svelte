<script lang="ts">
  import type { RefusedPimChange } from "../bridge/types";
  import { actionLabel, canOpen, itemLabel, noticeText, noticeTitle, reasonText, type RefusedModule } from "./refusedPim";

  let {
    items,
    module,
    accountName = () => null,
    narrow = false,
    onopen,
    ondismiss,
    ondismissall,
  }: {
    /** This module's refused changes, newest first. */
    items: RefusedPimChange[];
    module: RefusedModule;
    /** The account a line names; null when only one account has calendars or contacts. */
    accountName?: (accountId: number) => string | null;
    /** A narrow column: the buttons go under the reason (mockup `contacts-changes-refused`). */
    narrow?: boolean;
    onopen: (item: RefusedPimChange) => void;
    ondismiss: (item: RefusedPimChange) => void;
    ondismissall: () => void;
  } = $props();
</script>

<!-- Calendar and contacts changes the server refused (card ux-87, mockups `cal-changes-refused`, `contacts-changes-refused`). No Retry: a rolled-back change keeps no patch. -->
{#if items.length > 0}
  <section id="refused-{module}" class="notice refused" class:narrow aria-label="Changes not saved" tabindex="-1" data-refused={module}>
    <div class="head">
      <span class="dot" aria-hidden="true"></span>
      <p><strong>{noticeTitle(items.length)}</strong> {noticeText(items.length, module)}</p>
      {#if items.length > 1}
        <button class="quiet small" onclick={ondismissall}>Dismiss all</button>
      {/if}
    </div>
    <ul>
      {#each items as item (`${item.accountId}-${item.id}`)}
        {@const account = accountName(item.accountId)}
        <li>
          <div class="what"><strong>{actionLabel(item)}</strong> · {itemLabel(item)}{#if account}<span class="account">{account}</span>{/if}</div>
          <div class="why">{reasonText(item)}</div>
          <span class="buttons">
            {#if canOpen(item)}
              <button class="small" onclick={() => onopen(item)}>Open</button>
            {/if}
            <button class="quiet small" onclick={() => ondismiss(item)}>Dismiss</button>
          </span>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .refused {
    display: block;
    flex: none;
    margin: var(--space-2) var(--space-3) 6px;
    padding: var(--space-2) var(--space-3) var(--space-1);
    font-size: var(--text-sm);
  }
  .head {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  .head p {
    flex: 1;
    min-width: 0;
    margin: 0;
    line-height: 1.45;
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    margin-top: 5px;
    border-radius: var(--radius-full);
    border: 1.5px solid var(--sun-text);
  }
  strong {
    font-weight: var(--weight-strong);
  }
  button {
    border-color: var(--sun-line);
    flex: none;
  }
  .small {
    min-height: var(--control-h-sm);
    padding: 0 var(--space-3);
    font-size: var(--text-sm);
  }
  ul {
    list-style: none;
    margin: 6px 0 0 16px;
    padding: 0;
    max-height: 236px;
    overflow: auto;
  }
  li {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 1px 12px;
    align-items: center;
    padding: 6px 0;
    border-top: 1px solid var(--sun-line);
  }
  .what {
    min-width: 0;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .account {
    color: var(--text-secondary);
  }
  .account::before {
    content: "·";
    margin: 0 6px;
    color: var(--text-tertiary);
  }
  .why {
    grid-column: 1;
    color: var(--sun-text);
    line-height: 1.4;
  }
  .buttons {
    grid-column: 2;
    grid-row: 1 / span 2;
    display: flex;
    gap: 6px;
  }
  .narrow li {
    grid-template-columns: 1fr;
  }
  .narrow .what {
    white-space: normal;
  }
  .narrow .buttons {
    grid-column: 1;
    grid-row: auto;
    margin-top: var(--space-1);
  }
</style>
