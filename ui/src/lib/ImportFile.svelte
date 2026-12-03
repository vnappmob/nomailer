<script lang="ts">
  import { onMount } from "svelte";
  import { getBridge } from "../bridge";
  import type {
    Account,
    CoreBridge,
    CsvMapping,
    PimFile,
    PimPreview,
    PimRunResult,
  } from "../bridge";
  import { fieldLabel, fieldOfColumn, resultText, setColumnField } from "./importFile";

  let {
    accounts,
    accountId,
    onclose,
  }: { accounts: Account[]; accountId: number | null; onclose: () => void } = $props();

  let bridge: CoreBridge | null = null;
  let file = $state<PimFile | null>(null);
  let preview = $state<PimPreview | null>(null);
  let mapping = $state<CsvMapping[] | null>(null);
  let encoding = $state("");
  let account = $state<number | null>(null);
  let destinations = $state<{ id: number; name: string }[]>([]);
  // "new" or the id of an existing calendar or address book.
  let destination = $state("new");
  let newName = $state("");
  let result = $state<PimRunResult | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

  onMount(async () => {
    try {
      bridge = await getBridge();
      account = accountId ?? accounts[0]?.id ?? null;
    } catch (e) {
      error = errorText(e);
    }
  });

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

  async function loadDestinations() {
    if (!bridge || account === null || !file) return;
    destinations =
      file.kind === "calendar"
        ? (await bridge.calendar.listCalendars(account)).filter((c) => c.mayWrite)
        : (await bridge.listAddressBooks(account)).filter((b) => b.mayWrite);
    const fallback = destinations.find((d) => "isDefault" in d && d.isDefault);
    destination = "new";
    if (destinations.length === 0 && fallback) destination = String(fallback.id);
  }

  const pick = (kind: "calendar" | "contacts") =>
    act(async () => {
      const chosen = await bridge!.importPimPick(kind);
      if (!chosen) return;
      file = chosen;
      mapping = null;
      encoding = "";
      result = null;
      preview = await bridge!.importPimPreview(chosen.token);
      mapping = preview.csv?.mapping ?? null;
      newName = `Imported from ${chosen.name.replace(/\.[^.]+$/, "")}`;
      await loadDestinations();
    });

  const refresh = () =>
    act(async () => {
      if (!file) return;
      preview = await bridge!.importPimPreview(file.token, encoding || null, mapping);
    });

  function setField(column: number, field: string) {
    mapping = setColumnField(mapping ?? [], column, field === "" ? null : field);
    void refresh();
  }

  const run = () =>
    act(async () => {
      if (!file || account === null) return;
      result = await bridge!.importPimRun(
        file.token,
        account,
        destination === "new" ? null : Number(destination),
        destination === "new" ? newName.trim() : null,
        encoding || null,
        mapping,
      );
    });

  let noun = $derived(file?.kind === "calendar" ? "events" : "contacts");
  let ready = $derived(
    !!preview && preview.count > 0 && account !== null && (destination !== "new" || newName.trim() !== ""),
  );

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window onkeydown={key} />

<div class="backdrop" role="presentation">
  <div class="dialog dlg-l" role="dialog" aria-modal="true" aria-label="Import calendar or contacts from a file">
    <h2>Import a calendar or contacts</h2>

    {#if result && file}
      <p>{resultText(file.kind, result)}</p>
      <p class="muted">
        They are saved on this computer now and sent to the server in the background; this also
        works offline.
      </p>
      <div class="buttons">
        <button class="primary" onclick={onclose}>Close</button>
      </div>
    {:else if file && preview}
      <p class="muted">
        {file.name}: {preview.count.toLocaleString("en")} {noun} found.
        {#each preview.skipped as s (s.class)}
          {s.count} {s.class} skipped.
        {/each}
        {#if preview.unreadable > 0}{preview.unreadable} could not be read.{/if}
      </p>

      {#if preview.csv}
        <h3>Match columns</h3>
        <div class="grid">
          <table>
            <thead>
              <tr><th>Column in file</th><th>Contact field</th></tr>
            </thead>
            <tbody>
              {#each preview.csv.header as h, i (i)}
                <tr>
                  <td>{h || `Column ${i + 1}`}</td>
                  <td>
                    <select
                      aria-label="Field for {h}"
                      value={fieldOfColumn(mapping ?? [], i) ?? ""}
                      onchange={(e) => setField(i, e.currentTarget.value)}
                    >
                      <option value="">Don't import</option>
                      {#each mapping ?? [] as m (m.field)}
                        <option value={m.field}>{fieldLabel(m.field)}</option>
                      {/each}
                    </select>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
        <label class="field">
          Text encoding (change it if accents look wrong)
          <select bind:value={encoding} onchange={() => void refresh()}>
            <option value="">Automatic</option>
            <option value="utf-8">UTF-8</option>
            <option value="windows-1252">Western European (Windows-1252)</option>
            <option value="windows-1258">Vietnamese (Windows-1258)</option>
          </select>
        </label>
      {/if}

      {#if preview.sample.length > 0}
        <h3>First {preview.sample.length}</h3>
        <ul class="sample">
          {#each preview.sample as s, i (i)}
            <li>{s.title} <span class="muted">{s.detail}</span></li>
          {/each}
        </ul>
      {/if}

      <label class="field">
        Account
        <select
          bind:value={account}
          onchange={() => void act(loadDestinations)}
        >
          {#each accounts as a (a.id)}
            <option value={a.id}>{a.name}</option>
          {/each}
        </select>
      </label>
      <label class="field">
        Import into
        <select bind:value={destination}>
          <option value="new">A new {file.kind === "calendar" ? "calendar" : "address book"}</option>
          {#each destinations as d (d.id)}
            <option value={String(d.id)}>{d.name}</option>
          {/each}
        </select>
      </label>
      {#if destination === "new"}
        <label class="field">
          Name
          <input type="text" bind:value={newName} />
        </label>
      {/if}
      <p class="muted">
        Items already in the destination with the same identity are not added twice.
      </p>
      {#if error}<p role="alert" class="error">{error}</p>{/if}
      <div class="buttons">
        <button onclick={() => ((file = null), (preview = null))}>Back</button>
        <button class="primary" disabled={busy || !ready} onclick={() => void run()}>
          Import {preview.count.toLocaleString("en")} {noun}
        </button>
      </div>
    {:else}
      <p>
        Add events from an iCalendar file (.ics), or contacts from a vCard file (.vcf) or a CSV
        file exported by Outlook.
      </p>
      <p class="muted">
        Calendars and contacts inside an Outlook data file (.pst) are imported with its mail.
      </p>
      {#if error}<p role="alert" class="error">{error}</p>{/if}
      <div class="buttons">
        <button onclick={onclose}>Cancel</button>
        <button disabled={busy || accounts.length === 0} onclick={() => void pick("calendar")}>
          Calendar file (.ics)…
        </button>
        <button
          class="primary"
          disabled={busy || accounts.length === 0}
          onclick={() => void pick("contacts")}
        >
          Contacts file (.vcf, .csv)…
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .dialog {
    max-height: 88vh;
    overflow: auto;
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
    font-size: var(--text-sm);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .grid {
    max-height: 30vh;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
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
  .sample {
    margin: 0;
    padding-left: var(--space-5);
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
</style>
