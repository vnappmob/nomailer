<script lang="ts">
  /**
   * "Change account settings…" (card ux-41, D51): the manual setup form
   * prefilled with the account's stored settings, Test, and Save only after
   * a test passed with exactly the values shown. A moved mailbox or another
   * server type is saved after the confirmation of what is kept and what is
   * downloaded again (slices 3 to 5, `SwitchConfirm`). Mockups:
   * the "Changing account settings" group of the design reference; see
   * "Changing account settings" in docs/06-design-system.md.
   */
  import { onMount } from "svelte";
  import type { Account, ConnectionSecurity, ConnectionSettings, CoreBridge, SaveChoices, ServerKind, SettingsTestReport } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import SwitchConfirm from "./SwitchConfirm.svelte";
  import {
    KIND_LABEL,
    KIND_SHORT,
    capabilityLines,
    failureWord,
    fieldsAt,
    incomingOf,
    portFor,
    problem,
    resultTitle,
    serverLabel,
    serverLine,
    serverWas,
    testedKey,
    textWas,
    verdictText,
    withKind,
    type FieldRef,
  } from "../lib/accountSettings";

  let {
    bridge,
    account,
    colour,
    initial = null,
    onsaved,
    onrepair,
    oncancel,
  }: {
    bridge: CoreBridge;
    account: Account;
    /** The account's colour, 1 to 8, for the dot beside its name. */
    colour: number | null;
    /** Settings to start from instead of the stored ones, found by Repair (slice 2); the stored ones still drive the "Was …" hints. */
    initial?: ConnectionSettings | null;
    onsaved: () => void;
    /** Opens Repair for the account (slice 2). */
    onrepair: () => void;
    oncancel: () => void;
  } = $props();

  let stored = $state<ConnectionSettings | null>(null);
  let kinds = $state<ServerKind[]>([]);
  let form = $state<ConnectionSettings | null>(null);
  let password = $state("");
  let loadError = $state<string | null>(null);
  let formError = $state<string | null>(null);
  let busy = $state<"test" | "save" | null>(null);
  let report = $state<SettingsTestReport | null>(null);
  /** The values `report` was made with; a change to any field clears the result. */
  let reportKey = $state<string | null>(null);
  /** The confirmation of a switch to a moved mailbox is shown. */
  let confirming = $state(false);

  let key = $derived(form ? testedKey(form, password) : "");
  let current = $derived(report !== null && reportKey === key ? report : null);
  let canSave = $derived(current?.passed === true && busy === null);
  let marked = $derived(new Set<FieldRef>((current?.servers ?? []).flatMap(fieldsAt)));
  let failed = $derived(current !== null && current.servers.some((s) => !s.signedIn));
  let verdict = $derived(current && form && stored ? verdictText(current, stored.kind, form.kind) : null);

  // Editing any field clears the result for good: going back to the tested
  // values needs a new test (D51, "Save only after a pass").
  $effect(() => {
    if (report !== null && reportKey !== key && busy === null) {
      report = null;
      reportKey = null;
    }
  });

  let firstField = $state<HTMLElement | null>(null);

  onMount(async () => {
    try {
      const got = await bridge.accountSettings(account.id);
      stored = got.settings;
      kinds = got.kinds;
      form = structuredClone($state.snapshot(initial) ?? got.settings);
    } catch (e) {
      loadError = e instanceof Error ? e.message : String(e);
    }
    queueMicrotask(() => firstField?.focus());
  });

  function chooseKind(kind: ServerKind) {
    if (!form || !stored) return;
    form = withKind($state.snapshot(form), stored, kind);
    formError = null;
  }

  function setSecurity(which: "incoming" | "outgoing", security: ConnectionSecurity) {
    const server = form?.[which];
    if (!form || !server) return;
    server.port = portFor(which === "outgoing" ? "smtp" : incomingOf(form.kind), security, server.port);
    server.security = security;
  }

  async function test() {
    if (!form || busy) return;
    formError = problem(form);
    if (formError) return;
    busy = "test";
    const tested = key;
    try {
      report = await bridge.testAccountSettings(account.id, $state.snapshot(form), password === "" ? null : password);
      reportKey = tested;
    } catch (e) {
      report = null;
      formError = e instanceof Error ? e.message : String(e);
    } finally {
      busy = null;
    }
  }

  async function save(choices?: SaveChoices) {
    if (!form || !current?.passed || busy !== null) return;
    // A moved mailbox is saved only after the user has seen what it means.
    if (current.verdict === "moved" && !choices) {
      confirming = true;
      return;
    }
    busy = "save";
    const tested = key;
    try {
      const outcome = await bridge.changeAccountSettings(
        account.id,
        $state.snapshot(form),
        password === "" ? null : password,
        choices,
      );
      if (outcome.saved) {
        password = "";
        onsaved();
        return;
      }
      // The second test, run when saving, did not pass: show why.
      confirming = false;
      report = outcome.report;
      reportKey = tested;
    } catch (e) {
      confirming = false;
      formError = e instanceof Error ? e.message : String(e);
    } finally {
      busy = null;
    }
  }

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
    if (e.key === "Escape" && busy === null) {
      e.preventDefault();
      e.stopPropagation();
      if (confirming) confirming = false;
      else oncancel();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions (Escape cancels, as the Cancel button) -->
<div class="backdrop" onkeydown={keys} use:toBody>
  <div class="dialog sheet" role="dialog" aria-modal="true" aria-labelledby="cs-title" aria-describedby="cs-who" data-change-settings={account.id}>
  <form
    class="frame"
    onsubmit={(e) => {
      e.preventDefault();
      void test();
    }}
  >
    <div class="hd">
      <span class="tile" aria-hidden="true"><Icon name="sliders" /></span>
      <div>
        <div class="step">Change account settings · {account.name}</div>
        <h2 id="cs-title">Server settings</h2>
        <span class="who" id="cs-who">
          <span class="dot" style={colour === null ? "" : `--acct: var(--cal-${colour});`} aria-hidden="true"></span>{account.name} · {account.username}
        </span>
        <p class="help">nomailer tests the new settings before it saves them. Your mail, folders and Outbox stay.</p>
      </div>
    </div>

    <div class="bd">
      {#if confirming && current}
        <SwitchConfirm
          report={current}
          busy={busy === "save"}
          onconfirm={(choices) => void save(choices)}
          oncancel={() => (confirming = false)}
        />
      {:else if loadError}
        <p class="error" role="alert">{loadError}</p>
      {:else if !form || !stored}
        <p class="muted">Loading…</p>
      {:else}
        <label class="fld">
          <span>Server type</span>
          <select value={form.kind} onchange={(e) => chooseKind((e.currentTarget as HTMLSelectElement).value as ServerKind)}>
            {#each kinds as k (k)}
              <option value={k}>{KIND_LABEL[k]}</option>
            {/each}
          </select>
        </label>

        {#if form.kind === "jmap"}
          <label class="fld">
            <span>Server address</span>
            <input
              bind:this={firstField}
              bind:value={form.server}
              type="url"
              spellcheck="false"
              autocomplete="url"
              class:invalid={marked.has("server")}
              aria-invalid={marked.has("server")}
            />
            {#if stored.kind === "jmap" && textWas(stored.server, form.server)}<span class="was">{textWas(stored.server, form.server)}</span>{/if}
          </label>
          <label class="fld">
            <span>User name</span>
            <input bind:value={form.username} spellcheck="false" autocomplete="username" />
            {#if textWas(stored.username, form.username)}<span class="was">{textWas(stored.username, form.username)}</span>{/if}
          </label>
          <span class="hint">Only secure addresses that start with https:// are accepted.</span>
        {:else}
          {#each ["incoming", "outgoing"] as const as which (which)}
            {@const server = form[which]}
            {#if server}
              {@const was = stored.kind === form.kind ? serverWas(stored[which], server) : null}
              <div class="group" role="group" aria-labelledby="cs-{which}">
                <div class="sl" id="cs-{which}">{which === "incoming" ? `Incoming (${KIND_SHORT[form.kind]})` : "Outgoing (SMTP)"}</div>
                <div class="g3">
                  <label class="fld">
                    <span>Host</span>
                    {#if which === "incoming"}
                      <input
                        bind:this={firstField}
                        bind:value={server.host}
                        spellcheck="false"
                        class:invalid={marked.has(`${which}.host`)}
                        aria-invalid={marked.has(`${which}.host`)}
                      />
                    {:else}
                      <input bind:value={server.host} spellcheck="false" class:invalid={marked.has(`${which}.host`)} aria-invalid={marked.has(`${which}.host`)} />
                    {/if}
                  </label>
                  <label class="fld port">
                    <span>Port</span>
                    <input
                      type="number"
                      min="1"
                      max="65535"
                      bind:value={server.port}
                      class:invalid={marked.has(`${which}.port`)}
                      aria-invalid={marked.has(`${which}.port`)}
                    />
                  </label>
                  <label class="fld">
                    <span>Security</span>
                    <select
                      value={server.security}
                      class:invalid={marked.has(`${which}.security`)}
                      aria-invalid={marked.has(`${which}.security`)}
                      onchange={(e) => setSecurity(which, (e.currentTarget as HTMLSelectElement).value as ConnectionSecurity)}
                    >
                      <option value="tls">SSL/TLS</option>
                      <option value="starttls">STARTTLS</option>
                    </select>
                  </label>
                  {#if was}<span class="was" data-was={which}>{was}</span>{/if}
                </div>
              </div>
            {/if}
          {/each}
          <div class="g2">
            <label class="fld">
              <span>User name</span>
              <input bind:value={form.username} spellcheck="false" autocomplete="username" placeholder="Same as the sending address" />
              {#if textWas(stored.username, form.username)}<span class="was">{textWas(stored.username, form.username)}</span>{/if}
            </label>
            <label class="fld">
              <span>Sending address</span>
              <input bind:value={form.email} type="email" spellcheck="false" />
              {#if stored.kind !== "jmap" && textWas(stored.email, form.email)}<span class="was">{textWas(stored.email, form.email)}</span>{/if}
            </label>
          </div>
          {#if form.kind === "pop3"}
            <div class="leave">
              <label class="choice"><input type="checkbox" bind:checked={form.leaveOnServer} />Leave messages on the server</label>
              {#if form.leaveOnServer}
                <label class="fld days">
                  <span>Delete them after this many days (0 keeps them)</span>
                  <input type="number" min="0" max="3650" bind:value={form.leaveDays} />
                </label>
              {/if}
            </div>
          {/if}
        {/if}

        {#if form.kind !== stored.kind}
          <p class="info" data-kind-change>
            <Icon name="info" size={14} />
            <span>Changing from {KIND_SHORT[stored.kind]} to {KIND_SHORT[form.kind]} downloads this account's mail again from the {KIND_SHORT[form.kind]} server{stored.kind === "pop3" ? "; the mail on this computer stays, under \u201cOn this computer\u201d" : ""}. Test shows whether the new settings work.</span>
          </p>
        {/if}

        <div class="gp">
          <label class="fld">
            <span>Password</span>
            <input
              type="password"
              bind:value={password}
              autocomplete="current-password"
              spellcheck="false"
              placeholder="Leave empty to keep the saved password"
              class:invalid={marked.has("password")}
              aria-invalid={marked.has("password")}
            />
          </label>
          <button type="submit" class="test" disabled={busy !== null}><Icon name="sync" />{busy === "test" ? "Testing…" : "Test"}</button>
        </div>

        {#if formError}
          <p class="error" role="alert">{formError}</p>
        {/if}

        {#if current}
          <div class="res" class:bad={failed} role={failed ? "alert" : "status"} data-test-result={failed ? "failed" : (current.verdict ?? "")}>
            <div class="r1">
              <span class="c" aria-hidden="true"><Icon name={failed ? "close" : "check"} size={14} /></span>
              <div>
                <b>{resultTitle(current)}</b>
                <small>{failed ? (current.servers.find((s) => !s.signedIn)?.message ?? "") : "Tested just now with the values above."}</small>
              </div>
            </div>
            <dl>
              {#each current.servers as s (s.role)}
                <dt>{serverLabel(s)}</dt>
                <dd>{serverLine(s)}</dd>
                <dd class={s.signedIn ? "ok" : "no"}>{s.signedIn ? "Signed in" : failureWord(s)}</dd>
              {/each}
            </dl>
            {#if failed}
              {#each current.servers.filter((s) => !s.signedIn).slice(1) as s (s.role)}
                <div class="vd plain"><Icon name="info" size={14} /><div>{s.message}</div></div>
              {/each}
            {:else if verdict}
              <div class="vd" class:moved={current.verdict !== "same"}>
                <Icon name={current.verdict === "same" ? "check" : "info"} size={14} />
                <div><b>{verdict.title}</b> {verdict.text}</div>
              </div>
              {#if capabilityLines(current).length > 0}
                <div class="caps">
                  {#each capabilityLines(current) as line (line)}<span>{line}</span>{/each}
                </div>
              {/if}
            {/if}
          </div>
        {/if}
      {/if}
    </div>

    {#if !confirming}
    <div class="sft">
      <button type="button" class="repair" data-repair-link onclick={onrepair} disabled={busy !== null}>Repair…</button>
      {#if !canSave}
        <span class="why">{failed ? "Your account keeps its current settings." : "Test the new settings before saving."}</span>
      {/if}
      <button type="button" onclick={oncancel} disabled={busy === "save"}>Cancel</button>
      <button type="button" class="primary" disabled={!canSave} onclick={() => void save()}>{busy === "save" ? "Saving…" : "Save"}</button>
    </div>
    {:else}
      <div class="sft-space"></div>
    {/if}
  </form>
  </div>
</div>

<style>
  /* Opened from the account's details sheet (card ux-64), which is at z-index 60: above it. */
  .backdrop {
    z-index: 70;
  }
  .sheet {
    width: min(540px, 94vw);
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  .frame {
    display: contents;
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
  }
  .fld {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    font-size: var(--text-sm);
    color: var(--text-secondary);
    min-width: 0;
  }
  .fld input,
  .fld select {
    color: var(--text);
    font-size: var(--text-md);
  }
  .invalid {
    border-color: var(--danger) !important;
  }
  .sl {
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-tertiary);
    margin-bottom: var(--space-1);
  }
  .g3 {
    display: grid;
    grid-template-columns: 1fr 72px 132px;
    gap: var(--space-2);
    align-items: end;
  }
  .g2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-2) var(--space-3);
  }
  .gp {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: var(--space-2);
    align-items: end;
  }
  .was {
    grid-column: 1 / -1;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    overflow-wrap: anywhere;
  }
  .hint {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .port input {
    appearance: textfield;
  }
  .port input::-webkit-inner-spin-button,
  .port input::-webkit-outer-spin-button {
    -webkit-appearance: none;
    margin: 0;
  }
  .leave {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
  }
  .days input {
    max-width: 6rem;
  }
  .test {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .info {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-sm);
  }
  .info :global(svg) {
    flex: none;
    margin-top: 2px;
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
  .res.bad {
    border-color: var(--danger);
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
    color: var(--text);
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
  .vd {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--line);
    color: var(--text-secondary);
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
  .caps {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: 0 var(--space-3) var(--space-2) calc(var(--space-3) + 22px);
    color: var(--text-secondary);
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
  }
  .repair {
    margin-right: auto;
  }
  .sft-space {
    height: var(--space-5);
  }
  .why {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
</style>
