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
  import { BridgeError } from "../bridge";
  import HelpLink from "../lib/HelpLink.svelte";
  import Icon from "../lib/Icon.svelte";
  import ServerSays from "../lib/ServerSays.svelte";
  import { appPassword, passwordLabel, savedHelp, savedRefused } from "../lib/signInProfile";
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
    paired = null,
  }: {
    bridge: CoreBridge;
    account: Account;
    /** The shell can change the server settings; else only the password (the web client). */
    canChange: boolean;
    /** Why the account cannot sign in, when the sheet was opened for that: the pinned error block, and the password first. */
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
    /**
     * The calendars and contacts account paired with this one that uses its
     * password (card p5-15, `settings-acct-sheet-password-paired`): a new
     * password is offered to it too.
     */
    paired?: Account | null;
  } = $props();

  /** Also update the paired account's password; ticked by default. */
  let alsoPaired = $state(true);
  const both = $derived(!!paired && alsoPaired);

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
  /** What the pinned block says about the last refused password; it stays until the next test. */
  let refusal = $state<string | null>(null);
  /** What the server said when it refused the last password (card p5-12). */
  let refusalSays = $state<string | null>(null);
  /** The password has not been typed since the sheet opened on a sign-in error: its outline is red. */
  let untouched = $state(true);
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
  /** The provider of the account's servers expects an app password (card p5-12). */
  let profile = $derived(appPassword(account.signInProfile));
  let refusedWords = $derived(profile ? savedRefused(profile) : null);
  let banner = $derived(signInError !== null && !fixed ? signInError : null);
  /** A refused password is said in the pinned block while the sheet shows a sign-in error, else under the field. */
  let passwordMarked = $derived(marked.has("password") || passwordError !== null || (banner !== null && !oauth && untouched));
  let shownError = $derived(banner && !oauth ? null : passwordError);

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
    // The password field is part of the form, which exists once the settings are read: it takes the focus
    // that the sign-in error asks for, after the sheet's own first focus.
    if (banner && !oauth) setTimeout(() => void focus("[data-password-field]"), 0);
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
          : `The server settings of ${account.name} were saved.`;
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
    const typed = password;
    try {
      await bridge.updatePassword(account.id, typed);
      password = "";
      refusal = null;
      refusalSays = null;
      if (banner) note = `Signed in. The password of ${account.name} was saved.`;
      else passwordNote = "Password saved.";
      if (paired && alsoPaired) {
        // Each server checks the new password before it is kept: the calendars keep their old one when refused.
        try {
          await bridge.updatePassword(paired.id, typed);
          passwordNote = "Passwords saved.";
        } catch (e) {
          passwordNote = `Saved for ${account.name}. Calendars and contacts refused it: ${e instanceof Error ? e.message : String(e)}`;
          // The two passwords now differ: the calendars stop claiming to share this one.
          await bridge.setDavSamePassword(paired.id, false).catch(() => {});
        }
      } else if (paired) {
        // Only the mail password changed: the calendars stop sharing it.
        await bridge.setDavSamePassword(paired.id, false).catch(() => {});
      }
      fixed = true;
      onpassword();
      void focus("[data-password-field]");
      return true;
    } catch (e) {
      passwordError = passwordFailure(e);
      // A refused app password keeps the profile's words in the pinned block.
      const auth = e instanceof BridgeError && e.kind === "auth";
      refusal = profile && auth ? null : passwordError;
      refusalSays = e instanceof BridgeError ? (e.serverSays ?? null) : null;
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

  /** The servers as a sign-in error shows them: the incoming one refused, the outgoing one not tried. */
  let signInRows = $derived.by(() => {
    if (!stored) return [];
    const line = (c: { host: string; port: number; security: ConnectionSecurity }) =>
      `${c.host}:${c.port} · ${c.security === "tls" ? "SSL/TLS" : "STARTTLS"}`;
    if (stored.kind === "jmap") return [{ label: "Server (JMAP)", line: hostOf(stored.server), word: "Refused" }];
    const rows = [];
    if (stored.incoming) rows.push({ label: `Incoming (${KIND_SHORT[stored.kind]})`, line: line(stored.incoming), word: "Refused" });
    if (stored.outgoing) rows.push({ label: "Outgoing (SMTP)", line: line(stored.outgoing), word: "Not tried" });
    return rows;
  });

  let summary = $derived.by(() => {
    if (!stored) return null;
    const host = stored.kind === "jmap" ? hostOf(stored.server) : (stored.incoming?.host ?? "");
    const offers = account.calendar || account.contacts ? "Mail, calendars and contacts." : "Mail only.";
    const outgoing = stored.outgoing ? ` Outgoing mail: ${stored.outgoing.host}.` : "";
    return { line: `${KIND_LABEL[stored.kind]} · ${host}`, sub: `${offers}${outgoing}` };
  });
</script>

{#snippet signInGroup()}
  <div class="af-g" role="group" aria-labelledby="as-signin" data-signin-group>
    <div class="af-h" id="as-signin">Sign-in</div>
    {#if form && stored}
      <label class="af-l" for="as-username">User name</label>
      <div class="af-c">
        <input
          id="as-username"
          bind:value={form.username}
          spellcheck="false"
          autocomplete="username"
          placeholder={form.kind === "jmap" ? undefined : "Same as the sending address"}
        />
        {#if textWas(stored.username, form.username)}<span class="af-help">{textWas(stored.username, form.username)}</span>{/if}
      </div>
    {/if}
    {#if oauth}
      <div class="af-l">Password</div>
      <div class="af-c">
        <span class="af-v">
          <span>Signs in with the server.</span>
          {#if !signingIn}
            <button type="button" data-sign-in-again onclick={() => (signingIn = true)}>Sign in again…</button>
          {/if}
        </span>
        {#if signingIn}
          <div class="signin" role="group" aria-label="Sign in again as {account.username}">
            <span class="af-help" class:error={passwordError !== null} role={passwordError ? "alert" : undefined}
              >{passwordError ??
                "NoMailer leaves this page to sign in and comes back; changes that have not reached the server yet are lost."}</span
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
      <label class="af-l" for="as-password">{passwordLabel(account.signInProfile)}</label>
      <div class="af-c">
        <input
          id="as-password"
          type="password"
          bind:value={password}
          autocomplete="current-password"
          spellcheck="false"
          placeholder={banner
            ? profile
              ? "New app password"
              : "Current password"
            : "Leave empty to keep the saved password"}
          class:invalid={passwordMarked}
          aria-invalid={passwordMarked}
          oninput={() => {
            untouched = false;
            passwordError = null;
          }}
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
        <span class="af-help" id="as-pw-note" class:error={shownError !== null} role={shownError ? "alert" : passwordNote ? "status" : undefined}>
          {#if !shownError && !passwordNote}<Icon name="lock" size={12} />{/if}{shownError ??
            passwordNote ??
            (bridge.settings.passwordsKept === "memory"
              ? "The password is kept in this tab's memory only. A new one is kept only if the server accepts it."
              : profile
                ? savedHelp(profile)
                : "The saved password is kept in the system keychain. A new one is kept only if the server accepts it.")}
        </span>
      </div>
      {#if paired && password !== ""}
        <div class="af-l"></div>
        <div class="af-c">
          <label class="af-v also"
            ><input type="checkbox" bind:checked={alsoPaired} data-also-paired={paired.id} />Also update for Calendars and contacts ({paired.host ?? paired.name})</label
          >
          <span class="af-help">Each server checks the new password before NoMailer keeps it.</span>
        </div>
      {/if}
    {/if}
  </div>
{/snippet}

{#snippet serverGroup(which: "incoming" | "outgoing")}
  {#if form && stored}
    {@const server = form[which]}
    {#if server}
      {@const was = stored.kind === form.kind ? serverWas(stored[which], server) : null}
      <div class="af-g" role="group" aria-labelledby="as-{which}">
        <div class="af-h" id="as-{which}">{which === "incoming" ? `Incoming (${KIND_SHORT[form.kind]})` : "Outgoing (SMTP)"}</div>
        <div class="af-l">Server</div>
        <div class="af-c">
          <div class="af-srv">
            <input
              bind:value={server.host}
              aria-label="Host"
              spellcheck="false"
              class:invalid={marked.has(`${which}.host`)}
              aria-invalid={marked.has(`${which}.host`)}
            />
            <input
              type="number"
              class="port"
              min="1"
              max="65535"
              aria-label="Port"
              bind:value={server.port}
              class:invalid={marked.has(`${which}.port`)}
              aria-invalid={marked.has(`${which}.port`)}
            />
            <select
              aria-label="Security"
              value={server.security}
              class:invalid={marked.has(`${which}.security`)}
              aria-invalid={marked.has(`${which}.security`)}
              onchange={(e) => setSecurity(which, (e.currentTarget as HTMLSelectElement).value as ConnectionSecurity)}
            >
              <option value="tls">SSL/TLS</option>
              <option value="starttls">STARTTLS</option>
            </select>
          </div>
          {#if was}<span class="af-help" data-was={which}>{was}</span>{/if}
        </div>
        {#if which === "outgoing"}
          <label class="af-l" for="as-sending">Sending address</label>
          <div class="af-c">
            <input id="as-sending" bind:value={form.email} type="email" spellcheck="false" />
            {#if stored.kind !== "jmap" && textWas(stored.email, form.email)}<span class="af-help">{textWas(stored.email, form.email)}</span>{/if}
          </div>
        {:else if form.kind === "pop3"}
          <div class="af-l">Messages</div>
          <div class="af-c">
            <label class="af-choice"><input type="checkbox" bind:checked={form.leaveOnServer} />Leave messages on the server</label>
          </div>
          {#if form.leaveOnServer}
            <label class="af-l" for="as-leave-days">Delete after</label>
            <div class="af-c">
              <input id="as-leave-days" type="number" class="days" min="0" max="3650" bind:value={form.leaveDays} />
              <span class="af-help">Days; 0 keeps them on the server.</span>
            </div>
          {/if}
        {/if}
      </div>
    {/if}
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
        {#if summary}
          <div class="sum" data-server-summary>
            <Icon name="mail" />
            <div><b>{summary.line}</b><small>{summary.sub}</small></div>
            <button type="button" class="small" data-check-published data-autofocus={focusCheck && !banner ? true : undefined} onclick={openRepair}
              ><Icon name="sync" size={14} />Check against published settings</button
            >
          </div>
        {/if}
        {#if loadError}
          <p class="error" role="alert">{loadError}</p>
        {:else if canChange && (!form || !stored)}
          <p class="muted">Loading…</p>
        {:else if form && stored}
          <!-- The form pattern of the sheet (card ux-70, mockups settings-acct-sheet-server and -password). -->
          <form
            class="af"
            data-change-settings={account.id}
            onsubmit={(e) => {
              e.preventDefault();
              if (passwordOnly) void savePassword();
              else if (formChanged) void test();
            }}
          >
            {#if banner}
              {@render signInGroup()}
            {/if}
            <div class="af-g">
              <label class="af-l" for="as-kind">Server type</label>
              <div class="af-c">
                <select id="as-kind" value={form.kind} onchange={(e) => chooseKind((e.currentTarget as HTMLSelectElement).value as ServerKind)}>
                  {#each kinds as k (k)}
                    <option value={k}>{KIND_LABEL[k]}</option>
                  {/each}
                </select>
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
              </div>
              {#if form.kind === "jmap"}
                <label class="af-l" for="as-jmap-server">Server address</label>
                <div class="af-c">
                  <input
                    id="as-jmap-server"
                    bind:value={form.server}
                    type="url"
                    spellcheck="false"
                    autocomplete="url"
                    class:invalid={marked.has("server")}
                    aria-invalid={marked.has("server")}
                  />
                  {#if stored.kind === "jmap" && textWas(stored.server, form.server)}<span class="af-help">{textWas(stored.server, form.server)}</span>{/if}
                  <span class="af-help">Only secure addresses that start with https:// are accepted.</span>
                </div>
              {/if}
            </div>
            {#if form.kind !== "jmap"}
              {@render serverGroup("incoming")}
              {@render serverGroup("outgoing")}
            {/if}
            {#if !banner}
              {@render signInGroup()}
            {/if}
            {#if formError}
              <p class="error" role="alert">{formError}</p>
            {/if}
            <!-- Enter in a field tests the values, as Test does. -->
            <button type="submit" hidden aria-hidden="true" tabindex="-1"></button>
          </form>
        {:else if !canChange}
          <!-- The web client changes only the password. -->
          <div class="af">{@render signInGroup()}</div>
        {/if}
      {/if}
    </div>

    {#if mode === "form" && !current && note}
      <div class="pin">
        <div class="res" role="status" data-settings-note>
          <div class="r1">
            <span class="c" aria-hidden="true"><Icon name="check" size={14} /></span>
            <div><b>{note}</b></div>
          </div>
        </div>
      </div>
    {:else if mode === "form" && !current && banner && !oauth && stored}
      <div class="pin">
        <div class="res bad" role="alert" data-signin-error>
          <div class="r1">
            <span class="c" aria-hidden="true"><Icon name="close" size={14} /></span>
            <div>
              <b
                >{refusedWords?.title ??
                  `Couldn't sign in to the ${stored.kind === "jmap" ? "JMAP" : KIND_SHORT[stored.kind]} server`}</b
              >
              <small
                >{refusal ??
                  refusedWords?.text ??
                  `${banner} Type the current password above, then Test and save password. If your provider moved your mailbox, use Check against published settings.`}</small
              >
              {#if profile}<HelpLink {bridge} url={profile.helpUrl} />{/if}
            </div>
          </div>
          <dl>
            {#each signInRows as r (r.label)}
              <dt>{r.label}</dt>
              <dd>{r.line}</dd>
              <dd class={r.word === "Not tried" ? "na" : "no"}>{r.word}</dd>
            {/each}
            {#if refusalSays}<dd class="apw-say"><ServerSays {bridge} text={refusalSays} /></dd>{/if}
          </dl>
        </div>
      </div>
    {:else if mode === "form" && current}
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
            {#each current.servers.filter((s) => !s.signedIn && s.serverSays) as s (s.role)}
              <dd class="apw-say"><ServerSays {bridge} text={s.serverSays ?? ""} /></dd>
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
      <span class="as-hint">NoMailer changes nothing by itself.</span>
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
        ><Icon name="lock" />{busy === "password" ? "Checking…" : both ? "Test and save passwords" : "Test and save password"}</button
      >
    </div>
  {:else}
    <div class="as-foot">
      <span class="as-hint">{banner
          ? profile
            ? "Paste a new app password to sign in again."
            : "Type the password to sign in again."
          : "Change a setting, then test and save it."}</span>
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
  .invalid {
    border-color: var(--danger) !important;
  }
  .row-acts {
    justify-content: flex-end;
  }
  .muted {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .row-acts {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: var(--space-3);
  }
  .af-c > .signin {
    width: 100%;
    max-width: 440px;
    box-sizing: border-box;
  }
  /* The form starts a step below the summary above it. */
  .sum ~ .af {
    margin-top: var(--space-2);
  }
  .af > .error {
    margin: 0;
  }
  .af-c > .info {
    max-width: 440px;
  }
  .signin {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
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
  dd.na {
    color: var(--text-tertiary);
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
  /* Card p5-12: the server's own words under the rows. */
  dd.apw-say {
    grid-column: 1 / -1;
    padding-top: 3px;
    border-top: 1px dashed var(--line);
    margin-top: 3px;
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
  .also {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
