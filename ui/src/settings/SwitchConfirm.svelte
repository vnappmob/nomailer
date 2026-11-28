<script lang="ts">
  /**
   * The confirmation before switching an account to a moved mailbox or
   * another server type (card ux-41, D51, "Confirmation"): what is kept,
   * what is downloaded again from the new server, and the pending changes
   * that are not made there; for a POP3 account on another POP3 server,
   * whether to download only new mail. Cancel has the focus.
   */
  import { onMount } from "svelte";
  import type { SaveChoices, SettingsTestReport } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { downloadedLines, keptLines, switchWarnings } from "../lib/accountSettings";
  import { fileSize } from "../lib/format";

  let {
    report,
    busy,
    onconfirm,
    oncancel,
  }: {
    report: SettingsTestReport;
    busy: boolean;
    onconfirm: (choices: SaveChoices) => void;
    oncancel: () => void;
  } = $props();

  let downloads = $state<"new" | "all">("new");
  let local = $state<"keep" | "upload">("keep");
  let cancel = $state<HTMLButtonElement | null>(null);

  let pending = $derived(report.pending ?? null);
  let hasLocal = $derived((report.localMail?.count ?? 0) > 0);

  onMount(() => queueMicrotask(() => cancel?.focus()));

  function confirm() {
    onconfirm({
      switchMailbox: true,
      downloadAll: downloads === "all",
      uploadLocal: local === "upload",
    });
  }
</script>

<div class="confirm" data-switch-confirm>
  {#if report.restartDownloads}
    <h3>Switch to the new POP3 server?</h3>
    <p>The mail on this computer stays as it is. Choose what to download from the new server.</p>
    <fieldset>
      <legend class="sr">Download from the new server</legend>
      <label class="choice"><input type="radio" bind:group={downloads} value="new" />Download only new mail
        <small>Mail already on the new server is taken to be the mail already downloaded.</small></label
      >
      <label class="choice"><input type="radio" bind:group={downloads} value="all" />Download everything on the server again
        <small>A message this computer already has is not stored twice.</small></label
      >
    </fieldset>
  {:else}
    <h3>Switch this account to the new server?</h3>
    <div class="groups">
      <section aria-labelledby="sc-kept">
        <h4 id="sc-kept"><Icon name="check" size={14} />Kept</h4>
        <ul>
          {#each keptLines(report) as line (line)}<li>{line}</li>{/each}
          {#each pending?.kept ?? [] as line, i (i)}<li>{line}</li>{/each}
        </ul>
      </section>
      <section aria-labelledby="sc-down">
        <h4 id="sc-down"><Icon name="sync" size={14} />Downloaded again from the new server</h4>
        <ul>
          {#each downloadedLines(report, fileSize) as line (line)}<li>{line}</li>{/each}
          {#each pending?.held ?? [] as line, i (i)}<li>{line}, once the message is on the new server</li>{/each}
        </ul>
      </section>
      {#if (pending?.notMade.length ?? 0) > 0}
        <section aria-labelledby="sc-not">
          <h4 id="sc-not"><Icon name="close" size={14} />Not made on the new server</h4>
          <ul>
            {#each pending?.notMade ?? [] as line, i (i)}<li>{line}</li>{/each}
          </ul>
        </section>
      {/if}
    </div>
    {#if hasLocal}
      <fieldset>
        <legend>Mail on this computer</legend>
        <label class="choice"><input type="radio" bind:group={local} value="keep" />Keep it apart, in "On this computer"</label>
        <label class="choice"><input type="radio" bind:group={local} value="upload" />Upload it to the server once the account has synced</label>
      </fieldset>
    {/if}
    {#each switchWarnings(report) as line (line)}
      <p class="warn"><Icon name="info" size={14} /><span>{line}</span></p>
    {/each}
  {/if}
  <div class="actions">
    <button type="button" bind:this={cancel} onclick={oncancel} disabled={busy}>Cancel</button>
    <button type="button" class="primary" onclick={confirm} disabled={busy}
      >{busy ? "Switching…" : report.restartDownloads ? "Switch" : "Switch and download"}</button
    >
  </div>
</div>

<style>
  .confirm {
    display: grid;
    gap: var(--space-3);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  h3 {
    margin: 0;
    font-size: var(--text-md);
    color: var(--text);
  }
  p {
    margin: 0;
  }
  .groups {
    display: grid;
    gap: var(--space-3);
  }
  h4 {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0 0 var(--space-1);
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  ul {
    margin: 0;
    padding-left: calc(var(--space-4) + 14px);
    display: grid;
    gap: 2px;
    overflow-wrap: anywhere;
  }
  fieldset {
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    padding: var(--space-2) var(--space-3);
    margin: 0;
    display: grid;
    gap: var(--space-2);
  }
  legend {
    font-weight: var(--weight-strong);
    color: var(--text);
    padding: 0 var(--space-1);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
  .choice {
    display: grid;
    grid-template-columns: auto 1fr;
    column-gap: var(--space-2);
    align-items: baseline;
    color: var(--text);
  }
  .choice small {
    grid-column: 2;
    color: var(--text-tertiary);
  }
  .warn {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  .warn :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--text-tertiary);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>
