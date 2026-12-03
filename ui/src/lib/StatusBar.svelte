<script lang="ts">
  import type { RulesSorted } from "../bridge";
  import { runningLine, sortedLine, sortedTitle } from "../settings/summary";
  import Icon from "./Icon.svelte";
  /**
   * The status bar (D28): sync state, outbox, and on the right automatic
   * replies and the number of accounts. Everything comes from state the
   * shell already has; nothing here starts a request.
   */
  let {
    syncing,
    progress = null,
    offline,
    error,
    lastSync,
    outbox,
    autoRepliesOn,
    accounts,
    updating = null,
    onupdating,
    onautoreplies,
    signIn = null,
    unsaved = 0,
    onsignin,
    onunsaved,
    onserversettings,
    rulesSorted = null,
    onrulessorted,
    rulesProgress = null,
  }: {
    syncing: boolean;
    /** The account a running sync is at, and the new messages found so far. */
    progress?: { name: string; at: number; total: number; stored: number } | null;
    offline: boolean;
    error: string | null;
    lastSync: Date | null;
    /** Messages waiting in the outbox. */
    outbox: number;
    autoRepliesOn: boolean;
    accounts: number;
    /** "Updating message list · 64%" while a message list is still downloading (card ux-36, D49), replacing "Up to date". */
    updating?: string | null;
    /** Opens Settings, Accounts. */
    onupdating?: () => void;
    onautoreplies: () => void;
    /** The name of the open account when its password was refused (ux-06, mockup "mail-error"). */
    signIn?: string | null;
    /** Changes that could not be saved. */
    unsaved?: number;
    /** Brings the sign-in banner into view. */
    onsignin?: () => void;
    /** Focuses the notice of changes not saved. */
    onunsaved?: () => void;
    /** Given when the error is that the server could not be reached: opens "Change account settings" (card ux-41). */
    onserversettings?: (() => void) | null;
    /** Rules on this computer sorted mail that arrived while NoMailer was closed (card p5-14; mail-rules-local-sorted). */
    rulesSorted?: RulesSorted | null;
    /** Opens the rules of that account. */
    onrulessorted?: () => void;
    /** Run rules now is sending its changes (card p5-14; settings-rules-local-run). */
    rulesProgress?: { done: number; total: number } | null;
  } = $props();

  const time = (d: Date) => d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
</script>

<footer class="status" aria-label="Status">
  <span class="item" role="status">
    {#if offline}
      <span class="dot off" aria-hidden="true"></span>Offline · changes are saved and will be sent when you reconnect
    {:else if syncing}
      <span class="dot busy" aria-hidden="true"></span>{#if progress}Syncing · {progress.name} {progress.at} of {progress.total} {progress.total === 1 ? "account" : "accounts"}{progress.stored > 0 ? ` · ${progress.stored} new` : ""}{:else}Updating…{/if}
    {:else if error}
      <span class="dot bad" aria-hidden="true"></span><span title={error}>Could not update · {error}</span>
    {:else if updating && lastSync}
      <button class="item link-like" data-updating onclick={onupdating}><span class="dot busy" aria-hidden="true"></span>{updating}</button>
    {:else if lastSync}
      <span class="dot ok" aria-hidden="true"></span>Up to date · {time(lastSync)}
    {:else}
      <span class="dot off" aria-hidden="true"></span>Not updated yet
    {/if}
  </span>
  {#if error && !offline && !syncing && onserversettings}
    <button class="item link-like" onclick={onserversettings}>Check server settings…</button>
  {/if}
  {#if signIn && onsignin}
    <button class="item link-like bad-text" onclick={onsignin}>{signIn}: sign-in needed</button>
  {/if}
  {#if unsaved > 0 && onunsaved}
    <button class="item link-like bad-text" onclick={onunsaved}>{unsaved} {unsaved === 1 ? "change" : "changes"} not saved</button>
  {/if}
  {#if rulesProgress && rulesProgress.done < rulesProgress.total}
    <span class="item" data-rules-progress><Icon name="rules" size={12} />{runningLine(rulesProgress.done, rulesProgress.total)}</span>
  {/if}
  {#if rulesSorted && rulesSorted.moved > 0}
    <button
      class="item link-like"
      data-rules-sorted
      title={sortedTitle(rulesSorted.account, rulesSorted.folders)}
      onclick={onrulessorted}><Icon name="rules" size={12} /><u>{sortedLine(rulesSorted.moved)}</u></button
    >
  {/if}
  {#if outbox > 0}
    <span class="item">Outbox: {syncing ? `sending ${outbox}` : `${outbox} waiting`}</span>
  {/if}
  <span class="spacer"></span>
  {#if autoRepliesOn}
    <button class="item link-like" onclick={onautoreplies}><span class="dot sun" aria-hidden="true"></span>Automatic replies on</button>
  {/if}
  {#if accounts > 1}
    <span class="item">{accounts} accounts</span>
  {/if}
</footer>

<style>
  .status {
    display: flex;
    align-items: center;
    gap: var(--space-5);
    /* The border is inside the 24 px, which is the grid row's height (F29). */
    box-sizing: border-box;
    height: var(--statusbar-h);
    min-width: 0;
    padding: 0 var(--space-4);
    background: var(--rail);
    border-top: 1px solid var(--line);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    white-space: nowrap;
  }
  .item {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .item span[title] {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .spacer {
    flex: 1;
  }
  .dot {
    flex-shrink: 0;
    width: 7px;
    height: 7px;
    border-radius: var(--radius-full);
  }
  .ok {
    background: var(--success);
  }
  .busy {
    background: var(--accent);
  }
  .bad {
    background: var(--danger);
  }
  .off {
    background: var(--text-disabled);
  }
  .sun {
    background: var(--sun);
    box-shadow: 0 0 0 1px var(--sun-line);
  }
  .link-like {
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: inherit;
    font-size: inherit;
  }
  .link-like:hover:not(:disabled) {
    background: none;
    color: var(--text);
  }
  .bad-text,
  .bad-text:hover:not(:disabled) {
    color: var(--danger);
  }
  .bad-text:hover:not(:disabled) {
    text-decoration: underline;
  }
</style>
