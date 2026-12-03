<script lang="ts">
  import type { Snippet } from "svelte";
  import { tick } from "svelte";
  import { BridgeError } from "../bridge";
  import type { Account, ConnectionSecurity, CoreBridge, DiscoveredServer } from "../bridge";
  import { foundRows, kindOf } from "./discovered";
  import HelpLink from "./HelpLink.svelte";
  import Icon from "./Icon.svelte";
  import OAuthAdd from "./OAuthAdd.svelte";
  import { oauthProfile } from "./oauthSignIn";
  import ServerSays from "./ServerSays.svelte";
  import { addHint, addRefused, addTip, appPassword } from "./signInProfile";
  import Sheet from "./Sheet.svelte";
  import { emptyServers, guessedFields, guessHosts, portFor, problem } from "./imapForm";
  import {
    emptyPop3Servers,
    guessHosts as guessPop3Hosts,
    portFor as pop3PortFor,
    problem as pop3Problem,
  } from "./pop3Form";

  let {
    bridge,
    onadded,
    notice = null,
    oncancel,
    sheet = false,
    lead,
  }: {
    bridge: CoreBridge;
    onadded: (a: Account) => void;
    notice?: string | null;
    /** Given where the form can be left (Settings): adds Cancel beside Continue. */
    oncancel?: () => void;
    /** Shown as a modal sheet (Settings) instead of a page; needs `oncancel`. */
    sheet?: boolean;
    /** Shown first in the sheet's body (the choice between mail and a calendar subscription). */
    lead?: Snippet;
  } = $props();

  let email = $state("");
  let password = $state("");
  let server = $state("");
  // "auto": find the server; "jmap": the address typed in `server`; "imap"
  // and "pop3": the IMAP or POP3 and SMTP fields below (desktop only).
  let kind = $state<"auto" | "jmap" | "imap" | "pop3">("auto");
  let servers = $state(emptyServers());
  let pop3 = $state(emptyPop3Servers());
  let imapUser = $state("");
  let busy = $state(false);
  let error = $state<string | null>(null);
  // Set once the server is found, until the user confirms or goes back.
  let found = $state<DiscoveredServer | null>(null);
  // The host names guessed from the address when discovery found nothing;
  // fields that still hold them are marked as guesses (card p2-auto-01).
  let guess = $state<{ imap: string; smtp: string } | null>(null);
  let guessed = $derived(kind === "imap" ? guessedFields(servers, guess) : { imap: false, smtp: false });
  /** What the server said about the refused sign-in behind `error` (card p5-12). */
  let errorSays = $state<string | null>(null);
  /** The found servers' provider expects an app password (card p5-12). */
  let profile = $derived(appPassword(found?.signInProfile));
  /** The found servers' provider signs in on its own page in the browser (card ux-62): no password. */
  let oauth = $derived(oauthProfile(found?.signInProfile));
  /** The provider's server refused the app password: the sheet stays on step 2 with the pinned block. */
  let refusal = $state<{ server: "incoming" | "outgoing"; serverSays: string | null } | null>(null);
  /** The password field is outlined in red until it is typed in. */
  let passwordMarked = $state(false);
  let passwordField = $state<HTMLInputElement | null>(null);
  let connectButton = $state<HTMLButtonElement | null>(null);

  /** The servers as the pinned block lists them: the one that refused, the other signed in or not tried. */
  let refusalRows = $derived.by(() => {
    if (!found || !refusal) return [];
    const outgoingRefused = refusal.server === "outgoing";
    return (found.servers ?? []).map((s) => {
      const outgoing = s.role === "smtp";
      const label = outgoing ? "Outgoing (SMTP)" : `Incoming (${s.role.toUpperCase()})`;
      const line = `${s.host}:${s.port} · ${s.security === "starttls" ? "STARTTLS" : "SSL/TLS"}`;
      const word = outgoing ? (outgoingRefused ? "Refused" : "Not tried") : outgoingRefused ? "Signed in" : "Refused";
      return { label, line, word };
    });
  });

  // Step 2 of a server that needs an app password opens with Connect focused, as the plain one.
  $effect(() => {
    if (profile && connectButton) setTimeout(() => connectButton?.focus(), 10);
  });

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  /** Shows a failure; the server's own words, when it said any, go with it. */
  function fail(e: unknown) {
    error = message(e);
    errorSays = e instanceof BridgeError ? (e.serverSays ?? null) : null;
  }

  async function connect(address: string, username = email.trim()) {
    const account = await bridge.addAccount(address, username, password);
    password = "";
    onadded(account);
  }

  function setSecurity(which: "imap" | "smtp", security: ConnectionSecurity) {
    if (which === "imap") {
      servers.imapPort = portFor("imap", security, servers.imapPort);
      servers.imapSecurity = security;
    } else {
      servers.smtpPort = portFor("smtp", security, servers.smtpPort);
      servers.smtpSecurity = security;
    }
  }

  function setPop3Security(which: "pop" | "smtp", security: ConnectionSecurity) {
    if (which === "pop") {
      pop3.popPort = pop3PortFor("pop", security, pop3.popPort);
      pop3.popSecurity = security;
    } else {
      pop3.smtpPort = pop3PortFor("smtp", security, pop3.smtpPort);
      pop3.smtpSecurity = security;
    }
  }

  /** Fills empty host fields from the email domain when IMAP or POP3 is chosen. */
  function chooseKind(next: "auto" | "jmap" | "imap" | "pop3") {
    kind = next;
    const guess = guessHosts(email);
    if (next === "imap" && guess) {
      servers.imapHost ||= guess.imap;
      servers.smtpHost ||= guess.smtp;
    }
    const popGuess = guessPop3Hosts(email);
    if (next === "pop3" && popGuess) {
      pop3.popHost ||= popGuess.pop;
      pop3.smtpHost ||= popGuess.smtp;
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (kind === "imap") {
      const why = problem(servers);
      if (why) {
        error = why;
        return;
      }
    }
    if (kind === "pop3") {
      const why = pop3Problem(pop3);
      if (why) {
        error = why;
        return;
      }
    }
    busy = true;
    error = null;
    errorSays = null;
    try {
      if (kind === "pop3") {
        const account = await bridge.addPop3Account(
          $state.snapshot(pop3),
          email.trim(),
          imapUser.trim(),
          password,
        );
        password = "";
        onadded(account);
      } else if (kind === "imap") {
        const account = await bridge.addImapAccount(
          $state.snapshot(servers),
          email.trim(),
          imapUser.trim(),
          password,
        );
        password = "";
        onadded(account);
      } else if (kind === "jmap" && server.trim()) {
        // A server address typed by hand skips discovery.
        await connect(server.trim());
      } else {
        // Nothing is sent but the domain until the user confirms the server.
        try {
          found = await bridge.discoverServer(email.trim());
          // The password typed at step 1 is never sent for a provider that signs in on its own page.
          if (oauthProfile(found.signInProfile)) password = "";
        } catch (e) {
          fallBackToGuess();
          throw e;
        }
      }
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  /**
   * Nothing was found: the IMAP and SMTP fields open, with host names
   * guessed from the address in the empty ones. Nothing connects to them
   * until the user presses Continue.
   */
  function fallBackToGuess() {
    const hosts = guessHosts(email);
    if (!bridge.offersImap || !hosts) return;
    guess = hosts;
    chooseKind("imap");
  }

  /** Signing in on the server's own page; this page is left. */
  async function signIn() {
    if (!bridge.oauth) return;
    busy = true;
    error = null;
    try {
      await bridge.oauth.signIn();
    } catch (e) {
      error = message(e);
      busy = false;
    }
  }

  async function confirm() {
    if (!found) return;
    busy = true;
    error = null;
    errorSays = null;
    try {
      await connect(found.sessionUrl, found.username ?? email.trim());
    } catch (e) {
      if (profile && e instanceof BridgeError && e.kind === "auth") {
        // The provider wants an app password: say so here, with the field to paste it in.
        refusal = { server: e.server ?? "incoming", serverSays: e.serverSays ?? null };
        passwordMarked = true;
        busy = false;
        await tick();
        passwordField?.focus();
        passwordField?.select();
        return;
      }
      fail(e);
      found = null;
      refusal = null;
    } finally {
      busy = false;
    }
  }

  function back() {
    found = null;
    refusal = null;
    passwordMarked = false;
  }

  /** "Set up manually…" from the OAuth step: the IMAP and SMTP fields, filled with guesses from the address. */
  function manual() {
    back();
    if (bridge.offersImap) chooseKind("imap");
    else chooseKind("jmap");
  }
</script>

{#snippet foundTable()}
  <section class="found" aria-label="Server found for {email.trim()}">
    <div class="found-head">
      <span class="ok" aria-hidden="true"><Icon name="check" size={14} /></span>
      <div>
        <strong>We found {profile ? `${profile.providerName} (${found?.host})` : found?.host}</strong>
        <small>{found ? kindOf(found) : ""} server for {email.trim()}. Connect?</small>
      </div>
    </div>
    <dl>
      {#each found ? foundRows(found) : [] as row (row.label)}
        <dt>{row.label}</dt>
        <dd>{#each row.lines as line, i (i)}<span>{line}</span>{/each}</dd>
      {/each}
    </dl>
  </section>
  <p class="hint">
    <Icon name="lock" size={12} /> Your password is sent only to this server, and only if you continue.
  </p>
  {#if error}
    <p role="alert" class="error">{error}</p>
    {#if errorSays}<p class="says-line"><ServerSays {bridge} text={errorSays} /></p>{/if}
  {/if}
{/snippet}

{#snippet appPasswordField()}
  {#if profile}
    <label class="fld">
      App password
      <input
        bind:this={passwordField}
        bind:value={password}
        type="password"
        required
        autocomplete="current-password"
        spellcheck="false"
        class:invalid={passwordMarked}
        aria-invalid={passwordMarked}
        aria-describedby={refusal ? undefined : "apw-hint"}
        data-password-field
        oninput={() => (passwordMarked = false)}
      />
      {#if !refusal}<span class="hint" id="apw-hint">{addHint(profile)}</span>{/if}
    </label>
    {#if !refusal}
      {@const tip = addTip(profile)}
      <div class="apw-tip" data-app-password-tip>
        <Icon name="info" size={14} />
        <div>
          <b>{tip.title}</b>
          <span>{tip.text}</span>
          <HelpLink {bridge} url={profile.helpUrl} />
        </div>
      </div>
    {/if}
  {/if}
{/snippet}

{#snippet refusalBlock()}
  {#if profile && refusal}
    {@const words = addRefused(profile)}
    <div class="res bad" role="alert" data-signin-error>
      <div class="r1">
        <span class="c" aria-hidden="true"><Icon name="close" size={14} /></span>
        <div>
          <b>{words.title}</b>
          <small>{words.text}</small>
          <HelpLink {bridge} url={profile.helpUrl} />
        </div>
      </div>
      <dl>
        {#each refusalRows as r (r.label)}
          <dt>{r.label}</dt>
          <dd>{r.line}</dd>
          <dd class={r.word === "Refused" ? "no" : r.word === "Signed in" ? "ok" : "na"}>{r.word}</dd>
        {/each}
        {#if refusal.serverSays}<dd class="apw-say"><ServerSays {bridge} text={refusal.serverSays} /></dd>{/if}
      </dl>
    </div>
  {/if}
{/snippet}

{#snippet intro()}
  {#if bridge.oauth}
    {#if notice}
      <p role="alert" class="error">{notice}</p>
    {/if}
    <button class="primary" type="button" onclick={signIn} disabled={busy}>
      Sign in with your mail server
    </button>
    <p class="hint">
      You sign in on your server's own page; NoMailer never sees your password. Or use an app
      password below.
    </p>
  {/if}
  <p class="hint">
    {kind === "auto"
      ? "Enter your email address and password. NoMailer finds the server for you."
      : "Enter your email address and password, then your provider's server settings."}
    Use an app password if your provider offers them.
  </p>
{/snippet}

{#snippet fields()}
  <label>
    Email address
    <input
      bind:value={email}
      type="email"
      placeholder="you@example.com"
      required
      autocomplete="username"
    />
  </label>
  <label>
    Password
    <input bind:value={password} type="password" required autocomplete="current-password" />
  </label>
  <details open={kind !== "auto"}>
    <summary><Icon name="chevronRight" size={12} />Advanced</summary>
    <fieldset class="kind">
      <legend>Server</legend>
      <label class="choice">
        <input
          type="radio"
          name="kind"
          checked={kind === "auto"}
          onchange={() => chooseKind("auto")}
        />
        Find it automatically
      </label>
      <label class="choice">
        <input
          type="radio"
          name="kind"
          checked={kind === "jmap"}
          onchange={() => chooseKind("jmap")}
        />
        JMAP server address
      </label>
      {#if bridge.offersImap}
        <label class="choice">
          <input
            type="radio"
            name="kind"
            checked={kind === "imap"}
            onchange={() => chooseKind("imap")}
          />
          IMAP and SMTP servers
        </label>
        <label class="choice">
          <input
            type="radio"
            name="kind"
            checked={kind === "pop3"}
            onchange={() => chooseKind("pop3")}
          />
          POP3 and SMTP servers
        </label>
      {/if}
    </fieldset>
    {#if kind === "jmap"}
      <label>
        Server address
        <input
          bind:value={server}
          placeholder="https://mail.example.com"
          autocomplete="url"
          required
        />
      </label>
    {:else if kind === "imap"}
      {#if guessed.imap || guessed.smtp}
        <p class="notice guess-note" id="guess-note">
          <Icon name="info" size={12} />
          <span>
            We could not find your server settings. The host names marked "Guess" come from your
            address and may be wrong: check them with your provider before you continue.
          </span>
        </p>
      {/if}
      {#each ["imap", "smtp"] as const as which (which)}
        <fieldset class="server">
          <legend>{which === "imap" ? "Incoming mail (IMAP)" : "Outgoing mail (SMTP)"}</legend>
          <div class="row">
            <label class="host">
              <span class="host-label">
                Host
                {#if guessed[which]}<span class="guess-tag">Guess</span>{/if}
              </span>
              {#if which === "imap"}
                <input
                  bind:value={servers.imapHost}
                  placeholder="imap.example.com"
                  required
                  aria-describedby={guessed.imap ? "guess-note" : undefined}
                />
              {:else}
                <input
                  bind:value={servers.smtpHost}
                  placeholder="smtp.example.com"
                  required
                  aria-describedby={guessed.smtp ? "guess-note" : undefined}
                />
              {/if}
            </label>
            <label class="port">
              Port
              {#if which === "imap"}
                <input type="number" min="1" max="65535" bind:value={servers.imapPort} />
              {:else}
                <input type="number" min="1" max="65535" bind:value={servers.smtpPort} />
              {/if}
            </label>
          </div>
          <label>
            Security
            <select
              value={which === "imap" ? servers.imapSecurity : servers.smtpSecurity}
              onchange={(e) =>
                setSecurity(which, (e.currentTarget as HTMLSelectElement).value as ConnectionSecurity)}
            >
              <option value="tls">SSL/TLS</option>
              <option value="starttls">STARTTLS</option>
            </select>
          </label>
        </fieldset>
      {/each}
      <label>
        User name
        <input bind:value={imapUser} autocomplete="username" placeholder="Same as the email address" />
      </label>
      <p class="hint">Connections are always encrypted. Your password is sent to both servers.</p>
    {:else if kind === "pop3"}
      {#each ["pop", "smtp"] as const as which (which)}
        <fieldset class="server">
          <legend>{which === "pop" ? "Incoming mail (POP3)" : "Outgoing mail (SMTP)"}</legend>
          <div class="row">
            <label class="host">
              Host
              {#if which === "pop"}
                <input bind:value={pop3.popHost} placeholder="pop.example.com" required />
              {:else}
                <input bind:value={pop3.smtpHost} placeholder="smtp.example.com" required />
              {/if}
            </label>
            <label class="port">
              Port
              {#if which === "pop"}
                <input type="number" min="1" max="65535" bind:value={pop3.popPort} />
              {:else}
                <input type="number" min="1" max="65535" bind:value={pop3.smtpPort} />
              {/if}
            </label>
          </div>
          <label>
            Security
            <select
              value={which === "pop" ? pop3.popSecurity : pop3.smtpSecurity}
              onchange={(e) =>
                setPop3Security(which, (e.currentTarget as HTMLSelectElement).value as ConnectionSecurity)}
            >
              <option value="tls">SSL/TLS</option>
              <option value="starttls">STARTTLS</option>
            </select>
          </label>
        </fieldset>
      {/each}
      <label class="choice">
        <input type="checkbox" bind:checked={pop3.leaveOnServer} />
        Leave messages on the server
      </label>
      {#if pop3.leaveOnServer}
        <label>
          Delete them from the server after this many days (0 keeps them)
          <input type="number" min="0" max="3650" bind:value={pop3.leaveDays} />
        </label>
      {/if}
      <label>
        User name
        <input bind:value={imapUser} autocomplete="username" placeholder="Same as the email address" />
      </label>
      <p class="hint">
        POP3 has one folder and no flags: folders, flags and Sent copies stay on this computer.
        Connections are always encrypted. Your password is sent to both servers.
      </p>
    {/if}
  </details>
{/snippet}

{#snippet problems()}
  {#if error}
    <p role="alert" class="error">{error}</p>
    {#if errorSays}<p class="says-line"><ServerSays {bridge} text={errorSays} /></p>{/if}
  {/if}
{/snippet}

{#snippet storedNote()}
  <p class="hint">
    {bridge.oauth
      ? "The password stays in this tab and is gone when you close it."
      : "The password is stored in the macOS Keychain, not in NoMailer's database."}
  </p>
{/snippet}

{#snippet formButtons()}
  {#if oncancel}
    <button type="button" onclick={oncancel} disabled={busy}>Cancel</button>
  {/if}
  <button class="primary" type="submit" disabled={busy}>
    {busy ? (kind === "auto" ? "Looking for your server…" : "Connecting…") : "Continue"}
  </button>
{/snippet}

{#snippet foundButtons()}
  <button type="button" onclick={back} disabled={busy}>Back</button>
  <button class="primary" type="button" onclick={confirm} disabled={busy} bind:this={connectButton}>
    {busy ? "Connecting…" : "Connect"}
  </button>
{/snippet}

{#if found && oauth}
  <OAuthAdd
    {bridge}
    email={email.trim()}
    {found}
    profile={oauth}
    sheet={sheet && !!oncancel}
    {onadded}
    onchange={back}
    onmanual={manual}
    onclose={sheet ? oncancel : undefined}
  />
{:else if sheet && oncancel}
  {#if found}
    <Sheet
      icon="user"
      step="Add account · step 2 of 2"
      title="Connect to your server"
      hint="We looked up your server from your email address."
      onclose={oncancel}
    >
      {@render lead?.()}
      <label class="fld">
        Email address
        <input value={email} type="email" readonly />
      </label>
      {@render appPasswordField()}
      {@render foundTable()}
      {@render refusalBlock()}
      {#snippet footer()}{@render foundButtons()}{/snippet}
    </Sheet>
  {:else}
    <Sheet
      icon={kind === "auto" ? "user" : "sliders"}
      step={kind === "auto" ? "Add account · step 1 of 2" : "Add account · manual setup"}
      title={kind === "auto" ? "Add your email account" : "Enter your server details"}
      hint={kind === "auto" ? undefined : "Your provider or IT team can give you the server settings."}
      onclose={oncancel}
      onsubmit={submit}
    >
      {@render lead?.()}
      {@render intro()}
      {@render fields()}
      {@render problems()}
      {@render storedNote()}
      {#snippet footer()}{@render formButtons()}{/snippet}
    </Sheet>
  {/if}
{:else if found}
  <div class="add-account">
    <h1>Mail server found</h1>
    {@render appPasswordField()}
    {@render foundTable()}
    {@render refusalBlock()}
    <div class="actions">
      {@render foundButtons()}
    </div>
  </div>
{:else}
  <form class="add-account" onsubmit={submit}>
    <h1>Add a mail account</h1>
    {@render intro()}
    {@render fields()}
    {@render problems()}
    <div class="actions">
      {@render formButtons()}
    </div>
    {@render storedNote()}
  </form>
{/if}

<style>
  .found {
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .found-head {
    display: flex;
    gap: var(--space-3);
    align-items: flex-start;
    padding: var(--space-4);
  }
  .found-head strong {
    display: block;
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .found-head small {
    display: block;
    margin-top: 2px;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .ok {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .found dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-2) var(--space-5);
    margin: 0;
    padding: var(--space-3) var(--space-4);
    border-top: 1px solid var(--line);
    font-size: var(--text-sm);
  }
  .found dt {
    color: var(--text-tertiary);
  }
  .found dd {
    margin: 0;
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .found dd span {
    display: block;
  }
  .add-account {
    box-sizing: border-box;
    max-width: 26rem;
    margin: 4rem auto;
    padding: var(--space-6) var(--space-7) var(--space-7);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  h1 {
    margin: 0 0 var(--space-2);
    font-size: var(--text-2xl);
    font-weight: var(--weight-strong);
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  details {
    font-size: var(--text-md);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  /* Groups read as titled sections, as in Settings, not as boxes whose
     border the legend cuts through (ux-02). */
  fieldset {
    border: 0;
    /* A shadow, not a border: WebKit cuts a fieldset's top border at its legend. */
    box-shadow: inset 0 1px 0 var(--line);
    padding: var(--space-4) 0 0;
    margin: var(--space-3) 0 var(--space-3);
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  legend {
    float: left;
    width: 100%;
    margin-bottom: calc(-1 * var(--space-2));
    padding: 0;
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    color: var(--text-secondary);
  }
  .port input {
    -moz-appearance: textfield;
    appearance: textfield;
  }
  .port input::-webkit-inner-spin-button,
  .port input::-webkit-outer-spin-button {
    -webkit-appearance: none;
    margin: 0;
  }
  label.choice {
    flex-direction: row;
    align-items: center;
  }
  .row {
    display: flex;
    gap: var(--space-3);
  }
  .host {
    flex: 1;
  }
  .port {
    width: 6rem;
  }
  /* A disclosure row in the app's own style, not the browser's triangle (ux-01). */
  summary {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    align-self: flex-start;
    margin-bottom: var(--space-3);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    font-weight: var(--weight-medium);
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary :global(.icon) {
    transition: transform var(--duration-fast) var(--ease);
  }
  details[open] > summary :global(.icon) {
    transform: rotate(90deg);
  }
  /* Buttons at the end, the primary last (macOS); a lone primary spans the form. */
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
  }
  .actions > :only-child {
    flex: 1;
  }
  .actions button {
    min-height: 34px;
  }
  .guess-note {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin: var(--space-3) 0 0;
    padding: var(--space-2) var(--space-3);
    font-size: var(--text-sm);
  }
  .guess-note :global(svg) {
    flex: none;
    margin-top: 3px;
  }
  .host-label {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  .guess-tag {
    padding: 0 var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--sun-soft);
    color: var(--sun-text);
    border: 1px solid var(--sun-line);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
  }
  input[readonly] {
    color: var(--text-secondary);
    background: var(--surface-sunken);
  }
  .hint {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
    margin: 0;
  }
  .error {
    color: var(--danger);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .says-line {
    margin: 0;
    font-size: var(--text-sm);
  }
  /* Card p5-12: the app password tip and the pinned refusal (mockups settings-add-account-app-password*). */
  input.invalid {
    border-color: var(--danger);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--danger) 22%, transparent);
  }
  .apw-tip {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: var(--radius-md);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-sm);
    line-height: 1.45;
  }
  .apw-tip > :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .apw-tip b {
    display: block;
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .apw-tip span {
    display: block;
    color: var(--text-secondary);
  }
  .res {
    border: 1px solid var(--danger);
    border-radius: var(--radius-md);
    background: var(--surface);
    overflow: hidden;
    font-size: var(--text-sm);
  }
  .r1 {
    display: flex;
    gap: var(--space-3);
    align-items: flex-start;
    padding: var(--space-2) var(--space-3);
    background: var(--danger-soft);
    color: var(--danger);
  }
  .r1 .c {
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-full);
    display: grid;
    place-items: center;
    background: var(--danger);
    color: var(--surface);
  }
  .r1 b {
    display: block;
    font-weight: var(--weight-strong);
    font-size: var(--text-md);
  }
  .r1 small {
    display: block;
    color: var(--danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .res dl {
    margin: 0;
    display: grid;
    grid-template-columns: 116px 1fr auto;
    gap: var(--space-1) var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--line);
  }
  .res dt {
    color: var(--text-tertiary);
  }
  .res dd {
    margin: 0;
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .res dd.ok {
    color: var(--success);
    font-weight: var(--weight-strong);
  }
  .res dd.no {
    color: var(--danger);
    font-weight: var(--weight-strong);
  }
  .res dd.na {
    color: var(--text-tertiary);
  }
  .res dd.apw-say {
    grid-column: 1 / -1;
    padding-top: 3px;
    border-top: 1px dashed var(--line);
    margin-top: 3px;
  }
</style>
