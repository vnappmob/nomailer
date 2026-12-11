<script lang="ts">
  import { onMount } from "svelte";
  import type { Account, CoreBridge, ProblemChoice } from "../bridge";
  import Icon from "./Icon.svelte";
  import ProblemReport from "./ProblemReport.svelte";
  import { canSend, defaultFrom, fromLabel, fromNote, problemChoices, sameChoice, senders } from "./reportProblem";

  /**
   * Report a problem (card ux-127, D104; screens `rp-dialog` to
   * `rp-cant-send` of the Design Reference): what happened, the problem
   * chosen in About and the problem report, sent to the support contact
   * from one of the user's accounts through the queue, or saved to a file.
   */
  let {
    bridge,
    accounts,
    selected = null,
    signIn = [],
    notSent = [],
    about: opened = null,
    onclose,
    onsent,
    onsettings,
  }: {
    bridge: CoreBridge;
    accounts: Account[];
    /** The account selected in the folder pane: From starts with it when it can send. */
    selected?: number | null;
    /** Accounts that must sign in again. */
    signIn?: number[];
    /** Accounts with a message not sent in the Outbox. */
    notSent?: number[];
    /** The problem the dialog was opened from, chosen in About. */
    about?: ProblemChoice | null;
    onclose: () => void;
    /** Queued: the draft the Outbox lists until it is sent. */
    onsent: (draftId: number) => void;
    /** "Set a support contact…": Settings, Diagnostics. */
    onsettings: () => void;
  } = $props();

  // The dialog is built once from what the app shows when it opens.
  /* svelte-ignore state_referenced_locally */
  const list = senders(accounts);
  /* svelte-ignore state_referenced_locally */
  const blocked = [...signIn, ...accounts.filter((a) => a.sendingOff).map((a) => a.id)];
  /* svelte-ignore state_referenced_locally */
  const choices = problemChoices(accounts, signIn, notSent, opened);
  /* svelte-ignore state_referenced_locally */
  let from = $state<number | null>(defaultFrom(list, signIn, selected));
  /* svelte-ignore state_referenced_locally */
  let aboutIndex = $state(opened ? choices.findIndex((c) => sameChoice(c, opened)) : -1);
  let description = $state("");
  let include = $state(true);
  let contact = $state<string | null>(null);
  let report = $state<string | null>(null);
  let previewing = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let saved = $state<string | null>(null);
  let area = $state<HTMLTextAreaElement | null>(null);

  const about = $derived(aboutIndex >= 0 ? (choices[aboutIndex] ?? null) : null);
  const fromAccount = $derived(list.find((a) => a.id === from) ?? null);
  const nobodyCanSend = $derived(list.length === 0 || list.every((a) => !canSend(a, blocked)));
  const note = $derived(fromNote(fromAccount, about, accounts, blocked));
  const hasContact = $derived(contact !== null && contact !== "");

  onMount(() => {
    void bridge
      .supportContact()
      .then((c) => (contact = c.trim()))
      .catch(() => (contact = ""));
    // The report is made when the dialog opens; Send sends the text the user could preview.
    void bridge
      .previewProblemReport()
      .then((t) => (report = t))
      .catch((e: unknown) => (error = errorText(e)));
    area?.focus();
  });

  function errorText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  async function send() {
    if (busy || from === null || nobodyCanSend || !hasContact) return;
    busy = true;
    error = null;
    try {
      const draft = await bridge.sendProblemReport({
        accountId: from,
        about,
        description,
        report: include ? report : null,
      });
      onsent(draft);
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  async function save() {
    if (busy) return;
    busy = true;
    error = null;
    saved = null;
    try {
      const name = await bridge.saveProblemReport(include ? (report ?? "") : "", about, description);
      if (name) saved = name;
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  function keys(e: KeyboardEvent) {
    if (previewing) return;
    if (e.key === "Escape" && !busy) {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      if (hasContact) void send();
      else void save();
    }
  }
</script>

<svelte:window onkeydown={keys} />

<div class="backdrop" role="presentation">
  <div class="dialog dlg-m rp" role="dialog" aria-modal="true" aria-labelledby="rp-title" data-report-problem>
    <h2 id="rp-title">Report a problem</h2>
    {#if contact === null}
      <p class="hint lead">&nbsp;</p>
    {:else if hasContact}
      <p class="hint lead">Your message goes to your support contact from your own mail account. A copy is kept in Sent Items.</p>
    {:else}
      <p class="hint lead">Describe the problem and save it with the problem report as a file.</p>
      <div class="note info" data-rp-no-contact>
        <Icon name="info" />
        <div>
          <b>No support contact is set.</b>
          <span>Save the report to a file, then attach it to an email to whoever helps you with NoMailer. <button type="button" class="link" onclick={onsettings}>Set a support contact…</button></span>
        </div>
      </div>
    {/if}
    {#if hasContact && nobodyCanSend}
      <div class="note err" role="alert" data-rp-cant-send>
        <Icon name="info" />
        <div>
          <b>None of your accounts can send mail right now.</b>
          <span>Save the report to a file and send it another way, for example from your phone or webmail.</span>
        </div>
      </div>
    {/if}

    <div class="form">
      {#if hasContact}
        <div class="row">
          <label for="rp-from">From</label>
          <div class="v">
            <select id="rp-from" bind:value={from} disabled={nobodyCanSend || list.length === 0}>
              {#each list as a (a.id)}
                <option value={a.id}>{fromLabel(a)}</option>
              {/each}
            </select>
            {#if note && !nobodyCanSend}<small data-rp-from-note>{note}</small>{/if}
          </div>
        </div>
        <div class="row">
          <span class="label">To</span>
          <span class="to" data-rp-to>Support &lt;{contact}&gt;</span>
        </div>
      {/if}
      <div class="row">
        <label for="rp-about">About</label>
        <div class="v">
          <select id="rp-about" bind:value={aboutIndex}>
            {#if choices.length > 0}
              <optgroup label="Problems NoMailer has now">
                {#each choices as c, i (i)}
                  <option value={i}>{c.label}</option>
                {/each}
              </optgroup>
            {/if}
            <option value={-1}>Something else</option>
          </select>
        </div>
      </div>
    </div>

    <div class="what">
      <label for="rp-what">What happened?</label>
      <textarea
        id="rp-what"
        bind:this={area}
        bind:value={description}
        rows="4"
        placeholder="For example: what you were doing, what you expected, and what happened instead."
      ></textarea>
    </div>

    <div class="opt">
      <input id="rp-include" type="checkbox" bind:checked={include} />
      <div>
        <span><label for="rp-include">Include the problem report</label> <button type="button" class="link preview" onclick={() => (previewing = true)} disabled={report === null}>Preview…</button></span>
        <small>App version, settings, account counts and recent log lines. No mail, addresses or passwords.</small>
      </div>
    </div>

    {#if error}<p role="alert" class="error">{error}</p>{/if}
    {#if saved}<p class="hint saved" role="status">Saved as {saved}.</p>{/if}

    <div class="buttons">
      {#if hasContact}
        <button type="button" class="quiet left" onclick={() => void save()} disabled={busy}>Save to file…</button>
        <button type="button" onclick={onclose}>Cancel</button>
        <button type="button" class="primary" onclick={() => void send()} disabled={busy || nobodyCanSend || from === null}>Send</button>
      {:else}
        <button type="button" onclick={onclose}>Cancel</button>
        <button type="button" class="primary" onclick={() => void save()} disabled={busy || contact === null}>Save to file…</button>
      {/if}
    </div>
  </div>
</div>

{#if previewing && report !== null}
  <ProblemReport text={report} onclose={() => (previewing = false)} />
{/if}

<style>
  .rp {
    display: flex;
    flex-direction: column;
  }
  h2 {
    margin: 0 0 var(--space-1);
  }
  .lead {
    margin: 0 0 14px;
    font-size: var(--text-sm);
    line-height: 1.45;
    color: var(--text-secondary);
  }
  .form {
    display: grid;
    gap: var(--space-3);
    margin-bottom: 14px;
  }
  .row {
    display: grid;
    grid-template-columns: 64px 1fr;
    align-items: center;
    gap: var(--space-4);
  }
  .row > label,
  .row > .label,
  .what > label {
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--text-secondary);
  }
  .v {
    display: grid;
    gap: var(--space-1);
  }
  .v select {
    width: 100%;
  }
  .to {
    padding: var(--space-1) 0;
    font-size: var(--text-md);
    color: var(--text);
  }
  small {
    display: block;
    font-size: var(--text-sm);
    line-height: 1.4;
    color: var(--text-tertiary);
  }
  .what {
    display: grid;
    gap: 6px;
  }
  textarea {
    min-height: 112px;
    resize: vertical;
    font-size: var(--text-md);
  }
  .opt {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin-top: 14px;
    font-size: var(--text-md);
    color: var(--text);
  }
  .opt input {
    margin-top: 2px;
    flex: none;
  }
  .preview {
    margin-left: var(--space-3);
  }
  .link {
    padding: 0;
    min-height: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--accent-hover);
    font: inherit;
    cursor: pointer;
  }
  .link:hover:not(:disabled) {
    text-decoration: underline;
  }
  .note {
    display: flex;
    gap: var(--space-3);
    margin: 0 0 14px;
    padding: var(--space-3) var(--space-4);
    border: 1px solid;
    border-radius: var(--radius-md);
    font-size: var(--text-md);
    line-height: 1.45;
  }
  .note :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .note b {
    display: block;
    margin-bottom: 2px;
  }
  .note.err {
    background: var(--danger-soft);
    border-color: color-mix(in srgb, var(--danger) 35%, transparent);
    color: var(--danger);
  }
  .note.info {
    background: var(--accent-soft, var(--surface-sunken));
    border-color: var(--line);
    color: var(--text);
  }
  .error,
  .saved {
    margin: var(--space-3) 0 0;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
  }
  .left {
    margin-right: auto;
  }
</style>
