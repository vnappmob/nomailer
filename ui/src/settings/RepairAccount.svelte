<script lang="ts">
  /**
   * "Check against published settings" (card ux-41, D51, slice 2; Repair):
   * the settings the account's email domain publishes next to the ones the
   * account has, and whether signing in with the current ones works. Nothing
   * is changed here: "Use these settings" fills the Server tab's form with the
   * found values, where the user tests and saves. Drawn inside the Server tab
   * of Account details (card ux-65); its footer holds Check again and the
   * action, from `report`. See "Repair" in docs/02-architecture.md.
   */
  import { onMount } from "svelte";
  import type { Account, CoreBridge, RepairReport } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import { REPAIR_LABEL, failureWord, repairValue, repairVerdict, serverLabel, serverLine, visibleRows } from "../lib/accountSettings";

  let {
    bridge,
    account,
    report = $bindable(null),
    busy = $bindable(true),
  }: {
    bridge: CoreBridge;
    account: Account;
    /** The last check's report, for the footer's action. */
    report?: RepairReport | null;
    busy?: boolean;
  } = $props();

  let error = $state<string | null>(null);
  let verdict = $derived(report ? repairVerdict(report) : null);
  let rows = $derived(report ? visibleRows(report.rows) : []);
  let failed = $derived(report !== null && !report.signedIn);

  /** Looks the settings up again (Check again). */
  export async function run() {
    busy = true;
    error = null;
    report = null;
    try {
      report = await bridge.repairAccount(account.id);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  onMount(() => void run());
</script>

<div class="repair" data-repair={account.id}>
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
              <tr><th scope="col">Setting</th><th scope="col">As set</th><th scope="col">As found</th></tr>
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
            <summary>Where NoMailer looked</summary>
            <ul>{#each report.tried as t (t)}<li>{t}</li>{/each}</ul>
          </details>
        {/if}
      {/if}
    </div>
</div>

<style>
  .bd {
    display: grid;
    gap: var(--space-3);
  }
  .muted {
    margin: 0;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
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
</style>
