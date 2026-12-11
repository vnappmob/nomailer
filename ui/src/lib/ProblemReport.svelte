<script lang="ts">
  import { getBridge } from "../bridge";

  let {
    onclose,
    text: given = null,
  }: {
    onclose: () => void;
    /**
     * The report Report a problem attaches (card ux-127): shown read only,
     * Close only; saving is the dialog's own button.
     */
    text?: string | null;
  } = $props();

  /* svelte-ignore state_referenced_locally */
  const attached = given !== null;
  /* svelte-ignore state_referenced_locally */
  let text = $state<string | null>(given);
  let error = $state<string | null>(null);
  let saved = $state<string | null>(null);
  let busy = $state(false);

  $effect(() => {
    if (attached) return;
    void getBridge()
      .then((b) => b.previewProblemReport())
      .then((t) => (text = t))
      .catch((e) => (error = String(e)));
  });

  async function save() {
    if (text === null) return;
    busy = true;
    error = null;
    try {
      const b = await getBridge();
      saved = await b.saveProblemReport(text);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="backdrop" class:stacked={attached} role="presentation">
  <div class="dialog dlg-l" role="dialog" aria-modal="true" aria-label="Problem report" data-problem-report>
    <h2>Problem report</h2>
    {#if attached}
      <p class="muted">
        This is exactly what is attached to your message, as nomailer-problem-report.txt. It has no email
        addresses, server names, subjects, message text or passwords.
      </p>
    {:else}
      <p class="muted">
        This is exactly what will be saved. It has no email addresses, server names, subjects, message
        text or passwords. Save it, then attach the file to an email to the maintainers.
      </p>
    {/if}
    {#if text === null && !error}
      <p class="muted">Preparing the report…</p>
    {:else if text !== null}
      <pre class="report">{text}</pre>
    {/if}
    {#if error}
      <p role="alert" class="error">{error}</p>
    {/if}
    {#if saved}
      <p class="muted">Saved as {saved}.</p>
    {/if}
    <div class="buttons">
      {#if attached}
        <button class="primary" onclick={onclose}>Close</button>
      {:else}
        <button onclick={onclose}>Close</button>
        <button class="primary" onclick={() => void save()} disabled={busy || text === null}>Save report…</button>
      {/if}
    </div>
  </div>
</div>

<style>
  /* Over Report a problem: lighter, since that dialog's backdrop is under it. */
  .stacked {
    z-index: 21;
    background: color-mix(in srgb, var(--backdrop) 60%, transparent);
  }
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  h2 {
    margin: 0;
  }
  .report {
    overflow: auto;
    flex: 1;
    min-height: 8rem;
    margin: 0;
    padding: var(--space-4);
    font-size: var(--text-sm);
    white-space: pre-wrap;
    word-break: break-all;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    font-family: var(--font-mono);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-4));
  }
</style>
