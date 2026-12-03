<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { getBridge } from "../bridge";
  import type {
    Account,
    CoreBridge,
    ImportJob,
    ImportProgress,
    ImportReport,
    PstPreview,
  } from "../bridge";

  let {
    accounts,
    accountId,
    onclose,
  }: { accounts: Account[]; accountId: number | null; onclose: () => void } = $props();

  let bridge: CoreBridge | null = null;
  let job = $state<ImportJob | null>(null);
  let progress = $state<ImportProgress | null>(null);
  let report = $state<ImportReport | null>(null);
  let preview = $state<PstPreview | null>(null);
  let selected = $state<Set<string>>(new Set());
  let target = $state("");
  let calendarTarget = $state("");
  let contactsTarget = $state("");
  let account = $state<number | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let stopListening: (() => void) | undefined;

  const numbers = new Intl.NumberFormat();
  const n = (value: number) => numbers.format(value);

  function errorText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  /** The unfinished job, or the most recent one while its result is shown. */
  async function loadJob(keepId?: number) {
    if (!bridge) return;
    const jobs = await bridge.importJobs();
    job =
      jobs.find((j) => j.id === keepId) ??
      jobs.find((j) => j.state !== "done") ??
      null;
    if (job && !job.active) {
      progress = null;
      report = await bridge.importReport(job.id);
    }
  }

  onMount(async () => {
    try {
      bridge = await getBridge();
      account = accountId ?? accounts[0]?.id ?? null;
      stopListening = await bridge.onImportProgress((p) => {
        progress = p;
        if (!p.active) void loadJob(p.job);
      });
      await loadJob();
    } catch (e) {
      error = errorText(e);
    }
  });

  onDestroy(() => stopListening?.());

  async function act(work: () => Promise<void>) {
    busy = true;
    error = null;
    try {
      await work();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  function stem(name: string): string {
    return name.replace(/\.pst$/i, "");
  }

  const pick = () =>
    act(async () => {
      const chosen = await bridge!.importPickPst();
      if (!chosen) return;
      preview = chosen;
      selected = new Set(
        chosen.folders.filter((f) => f.kind !== "other").map((f) => f.key),
      );
      target = `Imported from ${stem(chosen.name)}`;
      calendarTarget = `Imported from ${stem(chosen.name)}`;
      contactsTarget = `Imported from ${stem(chosen.name)}`;
    });

  function toggle(key: string, on: boolean) {
    const next = new Set(selected);
    if (on) next.add(key);
    else next.delete(key);
    selected = next;
  }

  const unitOf = (kind: string) =>
    kind === "calendar" ? "events" : kind === "contacts" ? "contacts" : "messages";
  const countOf = (kind: string) =>
    preview
      ? preview.folders
          .filter((f) => selected.has(f.key) && f.kind === kind)
          .reduce((sum, f) => sum + f.mailItems, 0)
      : 0;
  let chosenItems = $derived(countOf("mail"));
  let chosenEvents = $derived(countOf("calendar"));
  let chosenContacts = $derived(countOf("contacts"));
  let namesOk = $derived(
    (chosenItems === 0 || target.trim() !== "") &&
      (chosenEvents === 0 || calendarTarget.trim() !== "") &&
      (chosenContacts === 0 || contactsTarget.trim() !== ""),
  );

  const start = () =>
    act(async () => {
      if (!preview || account === null) return;
      const id = await bridge!.importStart(
        preview.token,
        account,
        [...selected],
        target.trim(),
        calendarTarget.trim(),
        contactsTarget.trim(),
      );
      preview = null;
      report = null;
      await loadJob(id);
    });

  const stop = () => act(async () => bridge!.importStop(job!.id));

  const resume = () =>
    act(async () => {
      await bridge!.importResume(job!.id);
      report = null;
      await loadJob(job!.id);
    });

  const discard = () =>
    act(async () => {
      await bridge!.importDiscard(job!.id);
      job = null;
      report = null;
      progress = null;
    });

  let counts = $derived(
    progress && job && progress.job === job.id ? progress : job,
  );
  let handled = $derived(counts ? counts.done + counts.failed + counts.skipped : 0);
  let percent = $derived(
    counts && counts.total > 0 ? Math.min(100, Math.round((handled / counts.total) * 100)) : 0,
  );
  let interrupted = $derived(job !== null && !job.active && job.state !== "done");
  /** A folder copied from another account (card ux-61, D66), worded as a copy. */
  let copying = $derived(job?.kind === "copy");

  function accountName(id: number): string {
    return accounts.find((a) => a.id === id)?.name ?? "the account";
  }

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window onkeydown={key} />

<div class="backdrop" role="presentation">
  <div class="dialog dlg-l" role="dialog" aria-modal="true" aria-label={copying ? "Copy to another account" : "Import a data file"}>
    <h2>{copying ? "Copy to another account" : "Import a data file (.pst)"}</h2>

    {#if job}
      <p class="muted" data-import-source>
        {#if copying}
          <strong>{job.name}</strong>, copied from {accountName(job.sourceAccountId ?? -1)} into {accountName(job.accountId)}.
        {:else}
          <strong>{job.name}</strong> into {accountName(job.accountId)}.
        {/if}
      </p>
      <div
        class="bar"
        role="progressbar"
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={percent}
        aria-label="Import progress"
      >
        <div class="fill" style:width="{percent}%"></div>
      </div>
      {#if counts}
        <p>
          {n(counts.done)} {copying ? "copied" : "imported"}, {n(counts.skipped)} skipped, {n(counts.failed)} failed, of
          {n(counts.total)} {copying ? "messages" : "items"}.
        </p>
      {/if}
      {#if job.active && progress && progress.job === job.id && progress.folders > 0}
        <p class="muted">
          Folder {progress.folder} of {progress.folders}: {progress.folderName}
        </p>
        {#if progress.waiting}
          <p class="muted">
            The server is busy or is limiting uploads. NoMailer waits and tries again; you can
            leave this running.
          </p>
        {/if}
      {/if}
      {#if job.state === "done"}
        <p>{copying ? "The copy is finished." : "The import is finished."}</p>
      {:else if interrupted}
        <p>
          {#if copying}
            {job.state === "running" ? "This copy was interrupted." : "This copy is stopped."}
            Resume continues where it stopped, without copying anything twice.
          {:else}
            {job.state === "running" ? "This import was interrupted." : "This import is stopped."}
            Resume continues where it stopped, without importing anything twice.
          {/if}
        </p>
      {/if}
      {#if job.error}
        <p role="alert" class="error">{job.error}</p>
      {/if}

      {#if error}
        <p role="alert" class="error">{error}</p>
      {/if}
      {#if report && !job.active}
        <details open={job.state === "done"}>
          <summary>Folders</summary>
          <table>
            <thead>
              <tr>
                <th>Folder</th>
                <th>{copying ? "In folder" : "In file"}</th>
                <th>{copying ? "Copied" : "Imported"}</th>
                <th>Skipped</th>
                <th>Failed</th>
                <th>On server</th>
              </tr>
            </thead>
            <tbody>
              {#each report.folders.filter((f) => f.selected) as f (f.path)}
                <tr class:mismatch={job.state === "done" && f.serverTotal !== null && f.serverTotal !== f.imported}>
                  <td>{f.path}{f.error ? " (could not be read)" : ""}</td>
                  <td>{n(f.sourceItems)}</td>
                  <td>{n(f.imported)}</td>
                  <td>{n(f.skipped)}</td>
                  <td>{n(f.failed)}</td>
                  <td>{f.serverTotal === null ? "–" : n(f.serverTotal)}</td>
                </tr>
                {#each f.classes as c (c.state + c.class)}
                  <tr class="class">
                    <td colspan="6">{c.state}: {c.class} ({n(c.count)})</td>
                  </tr>
                {/each}
              {/each}
            </tbody>
          </table>
          {#if copying}
            <p class="muted">
              Skipped messages were already in the folder they were copied to, or are no longer in
              the account they were copied from. The folders copied from are not changed.
            </p>
          {:else}
            <p class="muted">
              Skipped items are tasks, notes, distribution lists and other items NoMailer does not
              keep. Events and contacts are saved here first and sent to the server in the
              background, so “On server” counts only mail.
            </p>
          {/if}
        </details>
      {/if}

      <div class="buttons">
        {#if job.active}
          <button onclick={onclose}>Hide</button>
          <button onclick={() => void stop()} disabled={busy}>Stop</button>
        {:else if job.state === "done"}
          <button onclick={() => void discard()} disabled={busy}>Clear</button>
          <button class="primary" onclick={onclose}>Close</button>
        {:else}
          <button class="danger" onclick={() => void discard()} disabled={busy}>Discard</button>
          <button onclick={onclose}>Later</button>
          <button class="primary" onclick={() => void resume()} disabled={busy}>Resume</button>
        {/if}
      </div>
      {#if interrupted}
        <p class="muted small">
          {copying
            ? "Discard forgets this copy. Mail already copied stays on the server."
            : "Discard forgets this import. Mail already imported stays on the server."}
        </p>
      {/if}
    {:else if preview}
      <p class="muted">
        {preview.name}, {n(Math.round(preview.size / 1048576))} MB ({preview.format}). Choose the
        folders to import.
      </p>
      <ul class="tree">
        {#each preview.folders as f (f.key)}
          <li style:padding-left="calc({f.depth} * var(--space-5))">
            <label class:disabled={f.kind === "other"}>
              <input
                type="checkbox"
                checked={selected.has(f.key)}
                disabled={f.kind === "other"}
                onchange={(e) => toggle(f.key, e.currentTarget.checked)}
              />
              {f.parent === null ? preview.name : f.name}
              <span class="muted">
                {#if f.kind === "other"}
                  ({n(f.items)}, {f.otherKind}: not imported)
                {:else if f.mailItems !== f.items}
                  ({n(f.mailItems)} {unitOf(f.kind)}, {n(f.items - f.mailItems)} other items)
                {:else}
                  ({n(f.items)} {unitOf(f.kind)})
                {/if}
              </span>
            </label>
          </li>
        {/each}
      </ul>
      <label class="field">
        Account
        <select bind:value={account}>
          {#each accounts as a (a.id)}
            <option value={a.id}>{a.name}</option>
          {/each}
        </select>
      </label>
      {#if chosenItems > 0}
        <label class="field">
          New mail folder
          <input type="text" bind:value={target} />
        </label>
      {/if}
      {#if chosenEvents > 0}
        <label class="field">
          New calendar
          <input type="text" bind:value={calendarTarget} />
        </label>
      {/if}
      {#if chosenContacts > 0}
        <label class="field">
          New address book
          <input type="text" bind:value={contactsTarget} />
        </label>
      {/if}
      <p class="muted">
        {n(chosenItems)} messages, {n(chosenEvents)} events and {n(chosenContacts)} contacts will
        be copied to the server, into new folders. The file is not changed. You can stop and
        resume at any time.
      </p>
      {#if error}
        <p role="alert" class="error">{error}</p>
      {/if}
      <div class="buttons">
        <button onclick={() => (preview = null)}>Back</button>
        <button
          class="primary"
          onclick={() => void start()}
          disabled={busy || selected.size === 0 || account === null || !namesOk}
        >
          Import
        </button>
      </div>
    {:else}
      <p>
        Copy the mail, calendar and contacts in an Outlook data file (.pst) to your account on the
        server. Mail keeps its folders, read state, flags and attachments.
      </p>
      <p class="muted">
        In Outlook the file is usually in Documents\Outlook Files. Close Outlook before you start.
      </p>
      {#if error}
        <p role="alert" class="error">{error}</p>
      {/if}
      <div class="buttons">
        <button onclick={onclose}>Cancel</button>
        <button class="primary" onclick={() => void pick()} disabled={busy || accounts.length === 0}>
          {busy ? "Reading the file…" : "Choose file…"}
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .dialog {
    max-height: 88vh;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2 {
    margin: 0;
  }
  p {
    margin: 0;
  }
  .small {
    font-size: var(--text-sm);
  }
  .bar {
    height: 0.5rem;
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    border: 1px solid var(--line);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--accent);
    transition: width 0.3s;
  }
  .tree {
    list-style: none;
    margin: 0;
    padding: var(--space-2);
    overflow: auto;
    min-height: 8rem;
    max-height: 40vh;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
  }
  .tree label {
    display: flex;
    gap: var(--space-2);
    align-items: baseline;
    padding: 2px 0;
  }
  .tree .disabled {
    opacity: 0.6;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  details {
    overflow: auto;
    max-height: 40vh;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--text-sm);
  }
  th,
  td {
    text-align: left;
    padding: 2px var(--space-2);
    border-bottom: 1px solid var(--line);
  }
  th:not(:first-child),
  td:not(:first-child) {
    text-align: right;
  }
  tr.class td {
    color: var(--text-secondary);
    padding-left: var(--space-5);
    text-align: left;
  }
  tr.mismatch td {
    color: var(--danger);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
</style>
