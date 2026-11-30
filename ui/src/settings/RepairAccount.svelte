<script lang="ts">
  /**
   * "Repair…" (card ux-41, D51, slice 2): the settings the account's email
   * domain publishes next to the ones the account has, and whether signing
   * in with the current ones works. Nothing is changed here: "Use these
   * settings" opens "Change account settings…" with the found values filled
   * in, where the user tests and saves. See "Repair" in
   * docs/02-architecture.md.
   */
  import { onMount } from "svelte";
  import type { Account, ConnectionSettings, CoreBridge, RepairReport } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { REPAIR_LABEL, failureWord, repairValue, repairVerdict, serverLabel, serverLine, visibleRows } from "../lib/accountSettings";

  let {
    bridge,
    account,
    colour,
    onuse,
    onchange,
    onclose,
  }: {
    bridge: CoreBridge;
    account: Account;
    /** The account's colour, 1 to 8, for the dot beside its name. */
    colour: number | null;
    /** The user chose the found settings: open the change form with them. */
    onuse: (settings: ConnectionSettings) => void;
    /** Open the change form with the current settings. */
    onchange: () => void;
    onclose: () => void;
  } = $props();

  let report = $state<RepairReport | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(true);
  let first = $state<HTMLElement | null>(null);
  let closeButton = $state<HTMLElement | null>(null);
  let verdict = $derived(report ? repairVerdict(report) : null);
  let rows = $derived(report ? visibleRows(report.rows) : []);
  let failed = $derived(report !== null && !report.signedIn);

  async function run() {
    busy = true;
    error = null;
    report = null;
    try {
      report = await bridge.repairAccount(account.id);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
      // The primary action when there is one, else Close, so that Escape and Tab stay in the sheet.
      queueMicrotask(() => (first ?? closeButton)?.focus());
    }
  }

  onMount(() => void run());

  /** The sheet covers the whole window: it is moved out of the page, whose children have a width limit. */
  function toBody(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions (Escape closes, as the Close button) -->
<div class="backdrop" onkeydown={keys} use:toBody>
  <div class="dialog sheet" role="dialog" aria-modal="true" aria-labelledby="rp-title" aria-describedby="rp-who" data-repair={account.id}>
    <div class="hd">
      <span class="tile" aria-hidden="true"><Icon name="sync" /></span>
      <div>
        <div class="step">Repair · {account.name}</div>
        <h2 id="rp-title">Check server settings</h2>
        <span class="who" id="rp-who">
          <span class="dot" style={colour === null ? "" : `--acct: var(--cal-${colour});`} aria-hidden="true"></span>{account.name} · {account.username}
        </span>
        <p class="help">nomailer looks up what your email domain publishes, without sending your password, and signs in with the settings you have now. It changes nothing by itself.</p>
      </div>
    </div>

    <div class="bd">
      {#if busy}
        <p class="muted" role="status">Checking…</p>
      {:else if error}
        <p class="error" role="alert">{error}</p>
      {:else if report && verdict}
        <div class="res" class:bad={failed} data-repair-signin={failed ? "failed" : "ok"}>
          <div class="r1">
            <span class="c" aria-hidden="true"><Icon name={failed ? "close" : "check"} size={14} /></span>
            <div>
              <b>{failed ? "Signing in with your current settings fails" : "Signed in with your current settings"}</b>
              {#if failed}<small>{report.servers.find((s) => !s.signedIn)?.message ?? ""}</small>{/if}
            </div>
          </div>
          <dl>
            {#each report.servers as s (s.role)}
              <dt>{serverLabel(s)}</dt>
              <dd>{serverLine(s)}</dd>
              <dd class={s.signedIn ? "ok" : "no"}>{s.signedIn ? "Signed in" : failureWord(s)}</dd>
            {/each}
          </dl>
          {#if failed}
            {#each report.servers.filter((s) => !s.signedIn).slice(1) as s (s.role)}
              <div class="vd plain"><Icon name="info" size={14} /><div>{s.message}</div></div>
            {/each}
          {/if}
        </div>

        {#if report.found}
          <table class="cmp" aria-label="Settings as set and as found">
            <thead>
              <tr><th scope="col"><span class="sr-only">Setting</span></th><th scope="col">As set</th><th scope="col">As found</th></tr>
            </thead>
            <tbody>
              {#each rows as r (r.key)}
                <tr class:differs={r.differs} data-repair-row={r.key} data-differs={r.differs}>
                  <th scope="row">{REPAIR_LABEL[r.key]}</th>
                  <td>{repairValue(r.current)}</td>
                  <td>{repairValue(r.found)}{#if r.differs}<span class="mark"> · differs</span>{/if}</td>
                </tr>
              {/each}
              <tr data-repair-row="via">
                <th scope="row">Found through</th>
                <td>{"—"}</td>
                <td>{report.found.via}</td>
              </tr>
            </tbody>
          </table>
        {/if}

        <div class="vd" class:moved={report.outcome !== "match"} data-repair-outcome={report.outcome}>
          <Icon name={report.outcome === "match" ? "check" : "info"} size={14} />
          <div><b>{verdict.title}</b> {verdict.text}</div>
        </div>
        {#if report.outcome === "none" && report.tried.length > 0}
          <details class="tried">
            <summary>Where nomailer looked</summary>
            <ul>{#each report.tried as t (t)}<li>{t}</li>{/each}</ul>
          </details>
        {/if}
      {/if}
    </div>

    <div class="sft">
      <button type="button" onclick={() => void run()} disabled={busy}>Check again</button>
      <button type="button" onclick={onchange} disabled={busy}>Change settings…</button>
      {#if report?.found && report.canUse && verdict?.action}
        {@const found = report.found.settings}
        <button type="button" class="primary" bind:this={first} onclick={() => onuse(found)}>{verdict.action}</button>
      {/if}
      <button type="button" bind:this={closeButton} onclick={onclose}>Close</button>
    </div>
  </div>
</div>

<style>
  /* Opened from the account's details sheet (card ux-64), which is at z-index 60: above it. */
  .backdrop {
    z-index: 70;
  }
  .sheet {
    width: min(560px, 94vw);
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  .hd {
    display: flex;
    gap: var(--space-4);
    align-items: flex-start;
    padding: var(--space-5) var(--space-6) var(--space-1);
  }
  .tile {
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-md);
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .step {
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-tertiary);
  }
  h2 {
    margin: 0 0 var(--space-1);
  }
  .who {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-secondary);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--acct, var(--text-tertiary));
  }
  .help {
    margin: var(--space-1) 0 0;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .bd {
    display: grid;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-6) 0;
    min-height: 4rem;
  }
  .error {
    margin: 0;
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .res {
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    overflow: hidden;
    font-size: var(--text-sm);
  }
  .res.bad {
    border-color: var(--danger);
  }
  .r1 {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    padding: var(--space-2) var(--space-3);
  }
  .r1 .c {
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-full);
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .r1 b {
    display: block;
    font-weight: var(--weight-strong);
    font-size: var(--text-md);
  }
  .r1 small {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .res.bad .r1 {
    background: var(--danger-soft);
    color: var(--danger);
  }
  .res.bad .r1 .c {
    background: var(--danger);
    color: var(--surface);
  }
  .res.bad .r1 small {
    color: var(--danger);
  }
  dl {
    margin: 0;
    display: grid;
    grid-template-columns: 116px 1fr auto;
    gap: var(--space-1) var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--line);
  }
  dt {
    color: var(--text-tertiary);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  dd.ok {
    color: var(--success);
    font-weight: var(--weight-strong);
  }
  dd.no {
    color: var(--danger);
    font-weight: var(--weight-strong);
  }
  .cmp {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--text-sm);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
  }
  .cmp th,
  .cmp td {
    text-align: left;
    padding: var(--space-1) var(--space-3);
    border-top: 1px solid var(--line);
    overflow-wrap: anywhere;
    font-weight: normal;
  }
  .cmp thead th {
    border-top: none;
    color: var(--text-tertiary);
    font-weight: var(--weight-strong);
  }
  .cmp tbody th {
    color: var(--text-tertiary);
  }
  .cmp tr.differs td {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .mark {
    font-weight: var(--weight-strong);
  }
  .vd {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .vd :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--accent);
  }
  .vd.plain :global(svg),
  .vd.moved :global(svg) {
    color: var(--text-tertiary);
  }
  .vd b {
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .res .vd {
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--line);
  }
  .tried {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    overflow-wrap: anywhere;
  }
  .sft {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    justify-content: flex-end;
    margin-top: var(--space-4);
    padding: var(--space-3) var(--space-6) var(--space-4);
    border-top: 1px solid var(--line);
    background: var(--surface-sunken);
    flex-wrap: wrap;
  }
</style>
