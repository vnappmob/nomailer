<script lang="ts">
  /**
   * The Server tab of Account details (card ux-65; card ux-41, D51): the
   * account's server settings as a form, with the password as one of its
   * fields. Test, Save, the comparison with the published settings (Repair)
   * and the confirmation of a switch to a moved mailbox or another server type
   * are states of this tab, never a dialog of their own. The tab draws its body
   * and the sheet's footer, which changes with the state; while the form has
   * changes that are not saved, leaving the tab or closing the sheet turns the
   * footer into the unsaved bar. Every check of card ux-41 is the shell's:
   * Save is offered only after a passed test of exactly the values shown, and
   * a password is kept only if the server accepts it. Mockups:
   * `settings-acct-sheet-server*`, `-password`, `-signin-error` and `-unsaved`.
   */
  import { onMount, tick } from "svelte";
  import type {
    Account,
    ConnectionSecurity,
    ConnectionSettings,
    CoreBridge,
    RepairReport,
    SaveChoices,
    ServerKind,
    SettingsTestReport,
  } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import RepairAccount from "./RepairAccount.svelte";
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
    repairVerdict,
    resultTitle,
    serverLabel,
    serverLine,
    serverWas,
    testedKey,
    textWas,
    unchanged,
    verdictText,
    withKind,
    type FieldRef,
  } from "../lib/accountSettings";
  import { passwordFailure } from "../lib/syncStatus";

  let {
    bridge,
    account,
    canChange,
    signInError = null,
    focusCheck = false,
    leaving,
    dirty = $bindable(false),
    locked = $bindable(false),
    onstay,
    onproceed,
    onsaved,
    onpassword,
    ondone,
  }: {
    bridge: CoreBridge;
    account: Account;
    /** The shell can change the server settings; else only the password (the web client). */
    canChange: boolean;
    /** Why the account cannot sign in, when the sheet was opened for that: the banner, and the password first. */
    signInError?: string | null;
    /** Opened from a network error: "Check against published settings" takes the focus. */
    focusCheck?: boolean;
    /** The user asked to leave the tab or close the sheet while it has changes: the unsaved bar shows. */
    leaving: boolean;
    /** The tab has changes that are not saved. */
    dirty?: boolean;
    /** A confirmation step is open: the other tabs are off. */
    locked?: boolean;
    /** Keep editing: the leave is called off. */
    onstay: () => void;
    /** The changes were discarded or saved from the unsaved bar: the leave goes on. */
    onproceed: () => void;
    /** New server settings were saved; the account list is read again. */
    onsaved: () => void;
    /** A new password was saved. */
    onpassword: () => void;
    /** Done: closes the sheet. */
    ondone: () => void;
  } = $props();

  let mode = $state<"form" | "repair" | "confirm">("form");
  let stored = $state<ConnectionSettings | null>(null);
  let kinds = $state<ServerKind[]>([]);
  let form = $state<ConnectionSettings | null>(null);
  let password = $state("");
  let loadError = $state<string | null>(null);
  let formError = $state<string | null>(null);
  let busy = $state<"test" | "save" | "password" | "signin" | null>(null);
  let report = $state<SettingsTestReport | null>(null);
  /** The values `report` was made with; a change to any field clears the result. */
  let reportKey = $state<string | null>(null);
  let passwordError = $state<string | null>(null);
  /** What the tab says after a save: the settings or the password. */
  let note = $state<string | null>(null);
  let passwordNote = $state<string | null>(null);
  /** The OAuth row is open (an account that signs in with the server). */
  let signingIn = $state(false);
  /** A sign-in error that the saved password has since fixed is no longer shown. */
  let fixed = $state(false);

  let repair = $state<ReturnType<typeof RepairAccount> | null>(null);
  let repairReport = $state<RepairReport | null>(null);
  let repairBusy = $state(true);
  let repairVerdictNow = $derived(repairReport ? repairVerdict(repairReport) : null);
  let downloads = $state<"new" | "all">("new");
  let local = $state<"keep" | "upload">("keep");

  let root = $state<HTMLElement | null>(null);

  let key = $derived(form ? testedKey(form, password) : "");
  let current = $derived(report !== null && reportKey === key ? report : null);
  let canSave = $derived(current?.passed === true && busy === null);
  let marked = $derived(new Set<FieldRef>((current?.servers ?? []).flatMap(fieldsAt)));
  let failed = $derived(current !== null && current.servers.some((s) => !s.signedIn));
  let verdict = $derived(current && form && stored ? verdictText(current, stored.kind, form.kind) : null);
  let formChanged = $derived(form !== null && stored !== null && !unchanged(stored, form));
  /** Only the password was typed: one button tests and saves it, as Update password did (ux-05). */
  let passwordOnly = $derived(!formChanged && password !== "");
  let oauth = $derived(account.signIn === "server");
  let banner = $derived(signInError !== null && !fixed ? signInError : null);

  $effect(() => {
    dirty = formChanged || password !== "" || mode === "confirm";
  });
  $effect(() => {
    locked = mode === "confirm";
  });

  // Editing any field clears the result for good: going back to the tested
  // values needs a new test (D51, "Save only after a pass").
  $effect(() => {
    if (report !== null && reportKey !== key && busy === null) {
      report = null;
      reportKey = null;
    }
  });
  // A new edit hides what the last save said.
  $effect(() => {
    if (formChanged || password !== "") note = null;
  });
  $effect(() => {
    if (password !== "") passwordNote = null;
  });
  // The unsaved bar takes the focus on Keep editing.
  $effect(() => {
    if (leaving) void focus("[data-keep-editing]");
  });

  async function load() {
    if (!canChange) return;
    try {
      const got = await bridge.accountSettings(account.id);
      stored = got.settings;
      kinds = got.kinds;
      form = structuredClone(got.settings);
    } catch (e) {
      loadError = e instanceof Error ? e.message : String(e);
    }
  }

  onMount(async () => {
    await load();
    // Opened from a network error: the check is the next step. The summary appears only once the
    // settings are read; after the sheet's own first focus, which runs on the next task.
    if (focusCheck && !banner) setTimeout(() => void focus("[data-check-published]"), 0);
  });

  async function focus(selector: string) {
    await tick();
    root?.parentElement?.querySelector<HTMLElement>(selector)?.focus();
  }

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

  /** Saves the tested settings; true when they were saved. A moved mailbox first shows its confirmation. */
  async function save(choices?: SaveChoices): Promise<boolean> {
    if (!form || !current?.passed || busy !== null) return false;
    // A moved mailbox is saved only after the user has seen what it means.
    if (current.verdict === "moved" && !choices) {
      mode = "confirm";
      void focus("[data-switch-back]");
      return false;
    }
    busy = "save";
    const tested = key;
    const host = form.kind === "jmap" ? hostOf(form.server) : (form.incoming?.host ?? "");
    try {
      const outcome = await bridge.changeAccountSettings(account.id, $state.snapshot(form), password === "" ? null : password, choices);
      if (outcome.saved) {
        password = "";
        report = null;
        reportKey = null;
        mode = "form";
        fixed = true;
        await load();
        note = choices
          ? `${account.name} now uses ${host}. Its mail is downloading.`
          : `The server settings of ${account.name} were saved. nomailer is reconnecting; nothing is downloaded again.`;
        onsaved();
        // The buttons that were pressed are gone with the changes.
        void focus("[data-details-done]");
        return true;
      }
      // The second test, run when saving, did not pass: show why.
      mode = "form";
      report = outcome.report;
      reportKey = tested;
    } catch (e) {
      mode = "form";
      formError = e instanceof Error ? e.message : String(e);
    } finally {
      busy = null;
    }
    return false;
  }

  /** "Test and save password": signs in with the new password; the shell keeps it only when the server accepts it. */
  async function savePassword(): Promise<boolean> {
    if (busy !== null || password === "") return false;
    busy = "password";
    passwordError = null;
    try {
      await bridge.updatePassword(account.id, password);
      password = "";
      passwordNote = "Password saved.";
      fixed = true;
      onpassword();
      void focus("[data-password-field]");
      return true;
    } catch (e) {
      passwordError = passwordFailure(e);
      return false;
    } finally {
      busy = null;
    }
  }

  /** Leaves the page for the server's sign-in; the page comes back signed in. */
  async function signInAgain() {
    if (!bridge.oauth || busy !== null) return;
    busy = "signin";
    passwordError = null;
    try {
      await bridge.oauth.signIn();
    } catch (e) {
      passwordError = e instanceof Error ? e.message : String(e);
      busy = null;
    }
  }

  /** Puts the form back to the saved settings. */
  function discard() {
    if (stored) form = structuredClone($state.snapshot(stored));
    password = "";
    passwordError = null;
    formError = null;
    report = null;
    reportKey = null;
    mode = "form";
    void focus("[data-details-done]");
  }

  function openRepair() {
    note = null;
    repairReport = null;
    mode = "repair";
    void focus("[data-back-to-form]");
  }

  function backToForm(focusOn = "[data-check-published]") {
    mode = "form";
    void focus(focusOn);
  }

  /** "Use these settings": the form with the found values; the stored ones still drive the "Was …" hints. */
  function useFound(found: ConnectionSettings) {
    form = structuredClone($state.snapshot(found));
    report = null;
    reportKey = null;
    formError = null;
    backToForm("[data-test-settings]");
  }

  async function confirmSwitch() {
    await save({ switchMailbox: true, downloadAll: downloads === "all", uploadLocal: local === "upload" });
  }

  async function saveAndGo() {
    const done = passwordOnly ? await savePassword() : await save();
    if (done) onproceed();
    else onstay();
  }

  function discardAndGo() {
    discard();
    onproceed();
  }

  function keys(e: KeyboardEvent) {
    if (e.key !== "Escape" || e.defaultPrevented || busy !== null) return;
    if (leaving) {
      e.preventDefault();
      onstay();
    } else if (mode === "repair") {
      e.preventDefault();
      backToForm();
    } else if (mode === "confirm") {
      e.preventDefault();
      backToForm("[data-save-settings]");
    } else if (signingIn) {
      e.preventDefault();
      signingIn = false;
    }
  }

  function hostOf(server: string): string {
    try {
      return new URL(server).host;
    } catch {
      return server;
    }
  }

  let summary = $derived.by(() => {
    if (!stored) return null;
    const host = stored.kind === "jmap" ? hostOf(stored.server) : (stored.incoming?.host ?? "");
    const offers = account.calendar || account.contacts ? "Mail, calendars and contacts." : "Mail only.";
    const outgoing = stored.outgoing ? ` Outgoing mail: ${stored.outgoing.host}.` : "";
    return { line: `${KIND_LABEL[stored.kind]} · ${host}`, sub: `${offers}${outgoing}` };
  });
</script>

{#snippet passwordField()}
  {#if oauth}
    <div class="fld oauth">
      <span class="lbl">Password</span>
      <div class="oauth-line">
        <span>Signs in with the server.</span>
        {#if !signingIn}
          <button type="button" data-sign-in-again onclick={() => (signingIn = true)}>Sign in again…</button>
        {/if}
      </div>
      {#if signingIn}
        <div class="signin" role="group" aria-label="Sign in again as {account.username}">
          <span class="kc" class:error={passwordError !== null} role={passwordError ? "alert" : undefined}
            >{passwordError ??
              "nomailer leaves this page to sign in and comes back; changes that have not reached the server yet are lost."}</span
          >
          <div class="row-acts">
            <button type="button" onclick={() => (signingIn = false)} disabled={busy === "signin"}>Cancel</button>
            <button type="button" class="primary" disabled={busy === "signin"} onclick={() => void signInAgain()}
              >{busy === "signin" ? "Opening…" : "Sign in"}</button
            >
          </div>
        </div>
      {/if}
    </div>
  {:else}
    <label class="fld">
      <span class="lbl">Password</span>
      <input
        type="password"
        bind:value={password}
        autocomplete="current-password"
        spellcheck="false"
        placeholder={banner ? "Current password" : "Leave empty to keep the saved password"}
        class:invalid={marked.has("password") || passwordError !== null}
        aria-invalid={marked.has("password") || passwordError !== null}
        aria-describedby="as-pw-note"
        data-password-field
        data-autofocus={banner ? true : undefined}
        onkeydown={(e) => {
          if (e.key === "Enter" && passwordOnly) {
            e.preventDefault();
            void savePassword();
          }
        }}
      />
      <span class="kc" id="as-pw-note" class:error={passwordError !== null} role={passwordError ? "alert" : passwordNote ? "status" : undefined}>
        {#if !passwordError && !passwordNote}<Icon name="lock" size={12} />{/if}{passwordError ??
          passwordNote ??
          (bridge.settings.passwordsKept === "memory"
            ? "The password is kept in this tab's memory only. A new one is kept only if the server accepts it."
            : "The saved password is kept in the system keychain. A new one is kept only if the server accepts it.")}
      </span>
    </label>
  {/if}
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions (Escape goes back a step, as the Back buttons) -->
<div class="as-server" bind:this={root} onkeydown={keys}>
  <div class="as-body">
    <div class="as-scroll">
      {#if mode === "repair"}
        <div class="crumb">
          <button type="button" class="link back" data-back-to-form onclick={() => backToForm()}
            ><Icon name="chevronLeft" size={14} />Server settings</button
          ><span>· Check against published settings</span>
        </div>
        <RepairAccount bind:this={repair} {bridge} {account} bind:report={repairReport} bind:busy={repairBusy} />
      {:else if mode === "confirm" && current}
        <div class="crumb">
          <button type="button" class="link back" onclick={() => backToForm("[data-save-settings]")}
            ><Icon name="chevronLeft" size={14} />Server settings</button
          ><span>· {form && stored && form.kind !== stored.kind ? `Confirm the change from ${KIND_SHORT[stored.kind]} to ${KIND_SHORT[form.kind]}` : "Confirm the new server"}</span>
        </div>
        <SwitchConfirm report={current} bind:downloads bind:local />
      {:else}
        {#if banner}
          <div class="banner" role="alert" data-signin-banner>
            <Icon name="lock" />
            <div>
              <b>Can't sign in{summary ? ` to ${summary.line.split(" · ")[1]}` : ""}</b>
              <span>{banner} Type the current password below and save it. If your provider moved your mailbox, check the settings against the published ones.</span>
            </div>
          </div>
        {/if}
        {#if summary}
          <div class="sum" data-server-summary>
            <Icon name="mail" />
            <div><b>{summary.line}</b><small>{summary.sub}</small></div>
            <button type="button" class="small" data-check-published data-autofocus={focusCheck && !banner ? true : undefined} onclick={openRepair}
              ><Icon name="sync" size={14} />Check against published settings</button
            >
          </div>
        {/if}
        {#if note}
          <p class="saved" role="status" data-settings-note>{note}</p>
        {/if}
        {#if banner || !canChange}
          {@render passwordField()}
        {/if}
        {#if loadError}
          <p class="error" role="alert">{loadError}</p>
        {:else if canChange && (!form || !stored)}
          <p class="muted">Loading…</p>
        {:else if form && stored}
          <form
            class="form"
            data-change-settings={account.id}
            onsubmit={(e) => {
              e.preventDefault();
              if (passwordOnly) void savePassword();
              else if (formChanged) void test();
            }}
          >
            <label class="fld">
              <span class="lbl">Server type</span>
              <select value={form.kind} onchange={(e) => chooseKind((e.currentTarget as HTMLSelectElement).value as ServerKind)}>
                {#each kinds as k (k)}
                  <option value={k}>{KIND_LABEL[k]}</option>
                {/each}
              </select>
            </label>

            {#if form.kind !== stored.kind}
              <p class="info" data-kind-change>
                <Icon name="info" size={14} />
                <span
                  >Changing from {KIND_SHORT[stored.kind]} to {KIND_SHORT[form.kind]} downloads this account's mail again from the {KIND_SHORT[form.kind]} server{stored.kind ===
                  "pop3"
                    ? "; the mail on this computer stays, under “On this computer”"
                    : ""}. Test shows whether the new settings work.</span
                >
              </p>
            {/if}

            {#if form.kind === "jmap"}
              <label class="fld">
                <span class="lbl">Server address</span>
                <input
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
                <span class="lbl">User name</span>
                <input bind:value={form.username} spellcheck="false" autocomplete="username" />
                {#if textWas(stored.username, form.username)}<span class="was">{textWas(stored.username, form.username)}</span>{/if}
              </label>
              <span class="hint">Only secure addresses that start with https:// are accepted.</span>
            {:else}
              {#each ["incoming", "outgoing"] as const as which (which)}
                {@const server = form[which]}
                {#if server}
                  {@const was = stored.kind === form.kind ? serverWas(stored[which], server) : null}
                  <div class="group" role="group" aria-labelledby="as-{which}">
                    <div class="sl" id="as-{which}">{which === "incoming" ? `Incoming (${KIND_SHORT[form.kind]})` : "Outgoing (SMTP)"}</div>
                    <div class="g3">
                      <label class="fld">
                        <span class="lbl">Host</span>
                        <input bind:value={server.host} spellcheck="false" class:invalid={marked.has(`${which}.host`)} aria-invalid={marked.has(`${which}.host`)} />
                      </label>
                      <label class="fld port">
                        <span class="lbl">Port</span>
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
                        <span class="lbl">Security</span>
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
                  <span class="lbl">User name</span>
                  <input bind:value={form.username} spellcheck="false" autocomplete="username" placeholder="Same as the sending address" />
                  {#if textWas(stored.username, form.username)}<span class="was">{textWas(stored.username, form.username)}</span>{/if}
                </label>
                <label class="fld">
                  <span class="lbl">Sending address</span>
                  <input bind:value={form.email} type="email" spellcheck="false" />
                  {#if stored.kind !== "jmap" && textWas(stored.email, form.email)}<span class="was">{textWas(stored.email, form.email)}</span>{/if}
                </label>
              </div>
              {#if form.kind === "pop3"}
                <div class="leave">
                  <label class="choice"><input type="checkbox" bind:checked={form.leaveOnServer} />Leave messages on the server</label>
                  {#if form.leaveOnServer}
                    <label class="fld days">
                      <span class="lbl">Delete them after this many days (0 keeps them)</span>
                      <input type="number" min="0" max="3650" bind:value={form.leaveDays} />
                    </label>
                  {/if}
                </div>
              {/if}
            {/if}

            {#if !banner}
              {@render passwordField()}
            {/if}
            {#if formError}
              <p class="error" role="alert">{formError}</p>
            {/if}
            <!-- Enter in a field tests the values, as Test does. -->
            <button type="submit" hidden aria-hidden="true" tabindex="-1"></button>
          </form>
        {/if}
      {/if}
    </div>

    {#if mode === "form" && current}
      <div class="pin">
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
      </div>
    {/if}
  </div>

  {#if leaving}
    <div class="as-foot warn" role="group" aria-label="Changes not saved" data-unsaved-bar>
      <span class="as-hint"
        ><Icon name="info" size={14} />The server settings have changes that are not saved.{canSave && mode === "form" ? " They passed the test." : ""}</span
      >
      <button type="button" data-keep-editing onclick={onstay}>Keep editing</button>
      <button type="button" data-discard onclick={discardAndGo} disabled={busy !== null}>Discard changes</button>
      <button
        type="button"
        class="primary"
        data-unsaved-save
        disabled={mode !== "form" || !canSave}
        onclick={() => void saveAndGo()}>{busy === "save" ? "Saving…" : "Save"}</button
      >
    </div>
  {:else if mode === "confirm" && current}
    <div class="as-foot">
      <span class="as-hint">Nothing changes until you switch.</span>
      <button type="button" data-switch-back onclick={() => backToForm("[data-save-settings]")} disabled={busy !== null}>Back</button>
      <button type="button" class="primary" onclick={() => void confirmSwitch()} disabled={busy !== null}
        >{busy === "save" ? "Switching…" : current.restartDownloads ? "Switch" : "Switch and download"}</button
      >
    </div>
  {:else if mode === "repair"}
    <div class="as-foot">
      <span class="as-hint">nomailer changes nothing by itself.</span>
      <button type="button" onclick={() => void repair?.run()} disabled={repairBusy}>Check again</button>
      {#if repairReport?.found && repairReport.canUse && repairVerdictNow?.action}
        {@const found = repairReport.found.settings}
        <button type="button" class="primary" onclick={() => useFound(found)}>{repairVerdictNow.action}</button>
      {/if}
    </div>
  {:else if formChanged}
    <div class="as-foot">
      <span class="as-hint"
        >{canSave ? "Tested. Save applies the settings above." : failed ? "Your account keeps its current settings." : "Test the new settings before saving."}</span
      >
      <button type="button" class="quiet" onclick={discard} disabled={busy !== null}>Discard changes</button>
      <button type="button" data-test-settings onclick={() => void test()} disabled={busy !== null}><Icon name="sync" />{busy === "test" ? "Testing…" : "Test"}</button>
      <button type="button" class="primary" data-save-settings disabled={!canSave} onclick={() => void save()}>{busy === "save" ? "Saving…" : "Save"}</button>
    </div>
  {:else if passwordOnly}
    <div class="as-foot">
      <span class="as-hint">Only the password changed.</span>
      <button type="button" class="quiet" onclick={discard} disabled={busy !== null}>Discard changes</button>
      <button type="button" class="primary" data-save-password onclick={() => void savePassword()} disabled={busy !== null}
        ><Icon name="lock" />{busy === "password" ? "Checking…" : "Test and save password"}</button
      >
    </div>
  {:else}
    <div class="as-foot">
      <span class="as-hint">{banner ? "Type the password to sign in again." : "Change a setting, then test and save it."}</span>
      {#if banner && !oauth}
        <button type="button" data-save-password disabled><Icon name="lock" />Test and save password</button>
      {/if}
      <button type="button" class:primary={!banner} data-details-done onclick={ondone}>Done</button>
    </div>
  {/if}
</div>

<style>
  .as-server {
    display: contents;
  }
  .crumb {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.05em;
    text-transform: uppercase;
  }
  .crumb .back {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--accent);
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    letter-spacing: 0;
    text-transform: none;
  }
  .banner {
    display: flex;
    gap: var(--space-3);
    align-items: flex-start;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--danger);
    border-radius: var(--radius-md);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .banner :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .banner b {
    display: block;
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
  }
  .banner span {
    color: var(--text);
  }
  .sum {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    color: var(--text-secondary);
  }
  .sum > div {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .sum b {
    color: var(--text);
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  .sum small {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .sum button {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .saved {
    margin: 0;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .form {
    display: grid;
    gap: var(--space-3);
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
    max-width: none;
  }
  .invalid {
    border-color: var(--danger) !important;
  }
  .kc {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .kc.error {
    color: var(--danger);
  }
  .oauth-line,
  .row-acts {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--text);
    font-size: var(--text-md);
  }
  .row-acts {
    justify-content: flex-end;
  }
  .signin {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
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
  .was {
    grid-column: 1 / -1;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    overflow-wrap: anywhere;
  }
  .hint,
  .muted {
    margin: 0;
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
  .pin {
    flex: none;
    padding: var(--space-2) var(--space-5) var(--space-3);
    border-top: 1px solid var(--line);
    background: var(--surface-raised, var(--surface));
    box-shadow: 0 -6px 12px -8px color-mix(in srgb, var(--text) 30%, transparent);
    max-height: 55%;
    overflow: auto;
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
</style>
