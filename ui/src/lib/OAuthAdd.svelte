<script lang="ts">
  /**
   * Step 2 of Add account when the servers' sign-in profile is OAuth (card
   * ux-62, D84): no password; the provider's page opens in the system
   * browser through the bridge, the sheet waits for it, checks the mailbox
   * and adds the account. Every word comes from the profile (invariant 5).
   * In the Settings sheet and on the first-run card (mockups
   * `settings-add-account-microsoft*`, `onb-account-microsoft`).
   */
  import { tick } from "svelte";
  import type { Account, CoreBridge, DiscoveredServer, OAuthFinishOptions, OAuthProblem, SignInProfile } from "../bridge";
  import Icon from "./Icon.svelte";
  import OAuthDiagram from "./OAuthDiagram.svelte";
  import OAuthError from "./OAuthError.svelte";
  import ServerSays from "./ServerSays.svelte";
  import Sheet from "./Sheet.svelte";
  import {
    DESKTOP_ONLY,
    TIMEOUT_LINE,
    adminMail,
    belongsHint,
    keychainLine,
    oauthTip,
    problemView,
    signInTitle,
    type ErrorView,
  } from "./oauthSignIn";
  import { isHttps } from "./signInProfile";

  let {
    bridge,
    email,
    found,
    profile,
    sheet,
    onadded,
    onchange,
    onmanual,
    onclose,
  }: {
    bridge: CoreBridge;
    email: string;
    found: DiscoveredServer;
    profile: SignInProfile;
    /** In the Settings sheet; else the first-run card. */
    sheet: boolean;
    onadded: (a: Account) => void;
    /** Change, or Back: step 1 with the address kept. */
    onchange: () => void;
    /** Set up manually…: the manual server fields. */
    onmanual: () => void;
    /** Cancel or close the whole sheet (Settings only). */
    onclose?: () => void;
  } = $props();

  type Phase = "start" | "waiting" | "checking" | "admin" | "smtp_off" | "error";
  let phase = $state<Phase>("start");
  let timedOut = $state(false);
  let error = $state<ErrorView | null>(null);
  let consentUrl = $state("");
  let smtpSays = $state<string | null>(null);
  let signedInAs = $state("");
  let copied = $state(false);
  let busy = $state(false);
  /** Bumped by every new attempt and every cancel: answers of an older one are dropped. */
  let run = 0;
  let root = $state<HTMLElement | null>(null);

  /** The web client cannot open IMAP: it only says where to add the account. */
  let desktop = $derived(bridge.offersImap);
  let provider = $derived(profile.providerName);
  let tip = $derived(oauthTip(profile));

  function line(role: "imap" | "smtp"): string {
    const s = found.servers?.find((x) => x.role === role);
    return s ? `${s.host}:${s.port} · ${s.security === "starttls" ? "STARTTLS" : "SSL/TLS"}` : "";
  }
  function host(role: "imap" | "smtp"): string {
    return found.servers?.find((x) => x.role === role)?.host ?? "";
  }

  let title = $derived(phase === "checking" ? "Checking your mailbox…" : signInTitle(profile));
  let hint = $derived(
    phase === "checking"
      ? `${provider} signed you in. NoMailer is opening your mailbox.`
      : phase === "admin"
        ? `${provider} didn't let NoMailer in yet.`
        : phase === "smtp_off"
          ? "Your mailbox opened, but sending is turned off."
          : belongsHint(profile),
  );

  /** The button the phase starts on: the primary one, else the one that can act. */
  $effect(() => {
    const now = phase;
    void tick().then(() =>
      setTimeout(() => {
        if (now !== phase) return;
        const scope = sheet ? document : root;
        scope?.querySelector<HTMLElement>("[data-oauth-focus]")?.focus();
      }, 10),
    );
  });

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function show(problem: OAuthProblem) {
    const view = problemView(problem, profile, true);
    busy = false;
    if (view.kind === "admin") {
      consentUrl = view.consentUrl;
      copied = false;
      phase = "admin";
    } else if (view.kind === "smtp_off") {
      smtpSays = view.serverSays;
      phase = "smtp_off";
    } else if (view.kind === "timeout") {
      timedOut = true;
      phase = "start";
    } else {
      error = view.error;
      phase = "error";
    }
  }

  async function begin() {
    const mine = ++run;
    timedOut = false;
    error = null;
    phase = "waiting";
    try {
      await bridge.startOAuthSignIn({ server: found.sessionUrl, email });
      const step = await bridge.waitOAuthSignIn();
      if (mine !== run) return;
      if (!step.ok) return show(step.problem);
      signedInAs = step.signedInAs;
      await finish(mine);
    } catch (e) {
      if (mine === run) show({ kind: "other", message: message(e) });
    }
  }

  async function finish(mine: number, options?: OAuthFinishOptions) {
    phase = "checking";
    try {
      const done = await bridge.finishOAuthSignIn(options);
      if (mine !== run) return;
      if (done.ok) onadded(done.account);
      else show(done.problem);
    } catch (e) {
      if (mine === run) show({ kind: "other", message: message(e) });
    }
  }

  /** Cancel while the browser or the check runs: nothing is stored, back to the step. */
  function stop() {
    run++;
    void bridge.cancelOAuthSignIn().catch(() => undefined);
    busy = false;
    phase = "start";
  }

  function close() {
    if (phase === "waiting" || phase === "checking") {
      run++;
      void bridge.cancelOAuthSignIn().catch(() => undefined);
    }
    onclose?.();
  }

  function reopen() {
    void bridge.reopenOAuthSignIn().catch((e: unknown) => {
      run++;
      show({ kind: "other", message: message(e) });
    });
  }

  function useSignedIn(address: string) {
    signedInAs = address;
    void finish(++run, { useSignedIn: true });
  }

  function withoutSending() {
    busy = true;
    void finish(++run, { withoutSending: true });
  }

  async function copyLink() {
    try {
      await navigator.clipboard.writeText(consentUrl);
      copied = true;
      setTimeout(() => (copied = false), 2500);
    } catch {
      copied = false;
    }
  }

  /** The app's own address goes to the system's mail program, not to New message (card ux-141): the account to write from is being added. */
  function emailAdmin(e: MouseEvent) {
    e.preventDefault();
    // Copy link beside it still works when no program takes the address.
    void bridge.openMailAddress(adminMail(consentUrl)).catch(() => {});
  }

  function primary() {
    if (!error) return;
    if (error.primary === "retry") void begin();
    else if (error.primary === "use_signed_in" && error.strong?.[0]) useSignedIn(error.strong[0]);
  }

  /** Escape while waiting or checking is Cancel (back to the step), not a close of the sheet. */
  function keys(e: KeyboardEvent) {
    if (e.key === "Escape" && (phase === "waiting" || phase === "checking")) {
      e.preventDefault();
      e.stopPropagation();
      stop();
    }
  }
</script>

<svelte:window onkeydowncapture={keys} />

{#snippet ext()}<Icon name="external" size={12} />{/snippet}

{#snippet address(change: boolean)}
  <div class="fld">
    <span class="lbl" id="oauth-addr-label">Email address</span>
    <div class="addr" aria-labelledby="oauth-addr-label" data-oauth-address>
      <span>{email}</span>
      {#if change}<button type="button" class="link" onclick={onchange}>Change</button>{/if}
    </div>
  </div>
{/snippet}

{#snippet keyLine()}
  <p class="key"><Icon name="lock" size={14} />{keychainLine(profile)}</p>
{/snippet}

{#snippet foundBlock()}
  <section class="found" aria-label="Server found for {email}" data-oauth-found>
    <div class="r1">
      <span class="okc" aria-hidden="true"><Icon name="check" size={14} /></span>
      <div><b>{profile.serviceName}</b><small>Found through {found.via}.</small></div>
    </div>
    <dl>
      {#if line("imap")}<dt>Incoming</dt><dd>{line("imap")}</dd>{/if}
      {#if line("smtp")}<dt>Outgoing</dt><dd>{line("smtp")}</dd>{/if}
      <dt>Sign-in</dt><dd>On {provider}'s page, in your browser</dd>
    </dl>
  </section>
{/snippet}

{#snippet tipBlock()}
  <div class="tip" data-oauth-tip>
    <Icon name="globe" />
    <div><b>{tip.title}</b><span>{tip.text}</span></div>
  </div>
{/snippet}

{#snippet timeoutLine()}
  {#if timedOut}
    <p class="timeout" role="status" data-oauth-timeout><Icon name="clock" size={14} />{TIMEOUT_LINE}</p>
  {/if}
{/snippet}

{#snippet waitBlock()}
  <div class="wait" role="status" data-oauth-waiting>
    <span class="spin-icon"><Icon name="sync" size={26} /></span>
    <b>Continue in your browser</b>
    <p>Sign in to {provider} and allow NoMailer to read and send your mail. This window updates when you're done.</p>
    <small>The page stays valid for 5 minutes.</small>
  </div>
{/snippet}

{#snippet checkBlock()}
  <div class="steps" role="status" data-oauth-checking>
    <div><span class="okc" aria-hidden="true"><Icon name="check" size={11} /></span>Signed in to {provider} as {signedInAs || email}</div>
    <div><span class="spin-icon"><Icon name="sync" size={18} /></span>Opening your mailbox<small>{host("imap")}</small></div>
    <div class="wt"><span class="dot" aria-hidden="true"></span>Checking that you can send<small>{host("smtp")}</small></div>
  </div>
{/snippet}

{#snippet adminBlock()}
  <OAuthDiagram
    tone="sun"
    nodes={[
      { icon: "user", label: "You", state: "done", badge: "ok" },
      { icon: "shield", label: "Your admin approves", state: "now", badge: "wait", chip: { tone: "wait", text: "Waiting for approval" } },
      { icon: "mail", label: "Your mailbox", state: "later" },
    ]}
    arrows={["done", ""]}
    caption="Your admin must approve NoMailer once. Send them this link."
    whyTitle="Why?"
    whyHint="What your admin sees"
  >
    <div class="link-row" data-oauth-admin>
      <input class="consent" readonly value={consentUrl} aria-label="Link for your admin" />
      {#if copied}
        <span class="copied" role="status"><Icon name="check" size={12} />Link copied</span>
      {:else}
        <button type="button" class="primary" data-oauth-focus onclick={() => void copyLink()}>Copy link for your admin</button>
      {/if}
      <a class="button" href={adminMail(consentUrl)} data-oauth-mail onclick={emailAdmin}>Email your admin…</a>
    </div>
    {#snippet why()}
      <p>Your organization lets only approved apps read mail. An admin approves NoMailer once for everyone in the organization.</p>
      <p>Your admin opens the link and approves. Then choose Try again.</p>
    {/snippet}
  </OAuthDiagram>
{/snippet}

{#snippet smtpBlock()}
  <OAuthDiagram
    tone="sun"
    nodes={[
      { icon: "computer", label: "NoMailer", state: "done" },
      { icon: "mail", label: "Your mailbox", state: "done", badge: "ok" },
    ]}
    arrows={["done", "done"]}
    caption="You can read mail now. Sending stays off until your admin turns it on."
    whyTitle="Details"
    whyHint="SMTP AUTH is off"
  >
    {#snippet fork()}
      <div class="out ok"><Icon name="read" />Read mail<span class="mk ok"><Icon name="check" size={11} /></span></div>
      <div class="out no">
        <Icon name="send" />Send mail<span class="adm"><Icon name="shield" size={13} />Admin can turn on</span><span class="mk no"
          ><Icon name="close" size={11} /></span
        >
      </div>
    {/snippet}
    {#snippet why()}
      <p>Your organization turned off sending from mail apps (SMTP AUTH). Your admin can turn it on for your mailbox.</p>
      <dl class="rows">
        <dt>Incoming (IMAP)</dt><dd>{line("imap")}</dd><dd class="ok">Signed in</dd>
        <dt>Outgoing (SMTP)</dt><dd>{line("smtp")}</dd><dd class="no">Turned off</dd>
      </dl>
      {#if smtpSays}<p><ServerSays {bridge} text={smtpSays} /></p>{/if}
    {/snippet}
  </OAuthDiagram>
{/snippet}

{#snippet body()}
  {#if !desktop}
    {@render address(true)}
    {@render foundBlock()}
    <p class="desktop-only" role="status" data-oauth-desktop-only><Icon name="computer" size={14} />{DESKTOP_ONLY}</p>
  {:else if phase === "start"}
    {@render timeoutLine()}
    {@render address(true)}
    {@render foundBlock()}
    {@render tipBlock()}
    {@render keyLine()}
  {:else if phase === "waiting"}
    {@render address(false)}
    {@render waitBlock()}
    {@render keyLine()}
  {:else if phase === "checking"}
    {@render address(false)}
    {@render checkBlock()}
    {@render keyLine()}
  {:else if phase === "admin"}
    {@render address(false)}
    {@render adminBlock()}
  {:else if phase === "smtp_off"}
    {@render address(false)}
    {@render smtpBlock()}
  {:else if phase === "error" && error}
    {@render address(true)}
    <OAuthError {bridge} {error} incoming={line("imap")} />
  {/if}
{/snippet}

{#snippet buttons()}
  {#if !desktop}
    <button type="button" class="link lnk" onclick={onmanual}>Set up manually…</button>
    {#if onclose}<button type="button" onclick={close}>Cancel</button>{/if}
  {:else if phase === "start"}
    <button type="button" class="link lnk" onclick={onmanual}>Set up manually…</button>
    {#if onclose}<button type="button" onclick={close}>Cancel</button>{/if}
    <button type="button" class="primary" data-oauth-focus data-oauth-sign-in onclick={() => void begin()}
      >{signInTitle(profile)}{@render ext()}</button
    >
  {:else if phase === "waiting"}
    <span class="foot-hint">Waiting for {provider}…</span>
    <button type="button" data-oauth-focus data-oauth-reopen onclick={reopen}>Open the page again{@render ext()}</button>
    <button type="button" data-oauth-cancel onclick={stop}>Cancel</button>
  {:else if phase === "checking"}
    <span class="foot-hint">This takes a few seconds.</span>
    <button type="button" data-oauth-focus data-oauth-cancel onclick={stop}>Cancel</button>
  {:else if phase === "admin"}
    <button type="button" class="link lnk" onclick={onmanual}>Set up manually…</button>
    {#if onclose}<button type="button" onclick={close}>Cancel</button>{:else}<button type="button" onclick={onchange}>Back</button>{/if}
    <button type="button" onclick={() => void begin()}>Try again</button>
  {:else if phase === "smtp_off"}
    {#if onclose}<button type="button" onclick={close}>Cancel</button>{:else}<button type="button" onclick={stop}>Cancel</button>{/if}
    <button type="button" class="primary" data-oauth-focus disabled={busy} onclick={withoutSending}>Add without sending</button>
  {:else if phase === "error" && error}
    {#if error.openService && isHttps(profile.helpUrl)}
      <a
        class="link lnk open"
        href={profile.helpUrl}
        onclick={(e) => {
          e.preventDefault();
          void bridge.openLink(profile.helpUrl);
        }}>Open {error.openService}{@render ext()}</a
      >
    {/if}
    {#if error.primary === "use_signed_in"}
      <button type="button" onclick={() => void begin()}>Try again</button>
    {:else if onclose}
      <button type="button" onclick={close}>Cancel</button>
    {:else}
      <button type="button" onclick={onchange}>Back</button>
    {/if}
    {#if error.primary !== "none"}
      <button type="button" class="primary" data-oauth-focus onclick={primary}>{error.primaryLabel}</button>
    {/if}
  {/if}
{/snippet}

{#if sheet}
  <Sheet icon="user" step="Add account · step 2 of 2" {title} {hint} onclose={close}>
    <div class="oauth-body" bind:this={root} data-oauth-step={phase}>{@render body()}</div>
    {#snippet footer()}{@render buttons()}{/snippet}
  </Sheet>
{:else}
  <div class="add-account oauth-card" bind:this={root} data-oauth-step={phase}>
    <button type="button" class="link back" onclick={onchange}><Icon name="chevronLeft" size={14} />Back</button>
    <div class="hdr">
      <h1>{title}</h1>
      <p class="sub">{hint}</p>
    </div>
    {#if phase === "start" && desktop}
      {@render timeoutLine()}
      {@render address(true)}
      <dl class="mini" data-oauth-found>
        <b><Icon name="check" size={14} />{profile.serviceName}</b>
        {#if host("imap")}<dt>Incoming</dt><dd>{host("imap")}</dd>{/if}
        {#if host("smtp")}<dt>Outgoing</dt><dd>{host("smtp")}</dd>{/if}
      </dl>
      {@render tipBlock()}
      <button type="button" class="primary big" data-oauth-focus data-oauth-sign-in onclick={() => void begin()}
        >{signInTitle(profile)}{@render ext()}</button
      >
      <p class="next"><Icon name="globe" size={14} /><span>Your browser opens {provider}'s sign-in page. Come back here when it says you're signed in.</span></p>
    {:else}
      {@render body()}
      <div class="actions">{@render buttons()}</div>
    {/if}
  </div>
{/if}

<style>
  .oauth-body {
    display: grid;
    gap: var(--space-3);
    min-width: 0;
  }
  .fld {
    display: grid;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  .addr {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 30px;
    padding: 0 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface-sunken);
    color: var(--text);
    font-size: var(--text-md);
    box-sizing: border-box;
  }
  .addr span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .link {
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--accent);
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    cursor: default;
  }
  .found {
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .found .r1 {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    padding: var(--space-3) var(--space-4);
  }
  .found .r1 b {
    display: block;
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .found .r1 small {
    display: block;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .okc {
    flex: none;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-full);
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .found dl {
    display: grid;
    grid-template-columns: 120px 1fr;
    gap: var(--space-2) var(--space-4);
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
  .tip {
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
  .tip > :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .tip b {
    display: block;
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .tip span {
    display: block;
    color: var(--text-secondary);
  }
  .key,
  .timeout,
  .desktop-only {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .key :global(svg),
  .timeout :global(svg),
  .desktop-only :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .timeout,
  .desktop-only {
    padding: 10px 12px;
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    color: var(--text);
  }
  .wait {
    display: grid;
    justify-items: center;
    text-align: center;
    gap: 8px;
    padding: 22px 12px 18px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .wait b {
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
    color: var(--text);
  }
  .wait p {
    margin: 0;
    color: var(--text-secondary);
    font-size: var(--text-md);
    line-height: 1.45;
    max-width: 400px;
  }
  .wait small {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .steps {
    display: grid;
    gap: 6px;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    font-size: var(--text-md);
  }
  .steps div {
    display: flex;
    gap: 10px;
    align-items: center;
    color: var(--text);
    min-width: 0;
  }
  .steps div.wt {
    color: var(--text-tertiary);
  }
  .steps .okc {
    width: 18px;
    height: 18px;
  }
  .steps .dot {
    width: 18px;
    height: 18px;
    flex: none;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.5px var(--line-strong);
  }
  .steps small {
    margin-left: auto;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .link-row {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 10px;
    border-top: 1px solid var(--line);
  }
  .consent {
    flex: 1 1 0;
    width: 0;
    min-width: 0;
    text-overflow: ellipsis;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: var(--text-sm);
    color: var(--text-secondary);
    background: var(--surface-sunken);
  }
  .link-row button,
  .link-row .button {
    flex: none;
    white-space: nowrap;
  }
  /* "Email your admin…" is a mailto: link the system hands to the mail app; it looks like a button. */
  a.button {
    display: inline-flex;
    align-items: center;
    min-height: 30px;
    padding: 0 var(--space-4);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text);
    font-size: var(--text-md);
    text-decoration: none;
    box-sizing: border-box;
  }
  a.button:hover {
    background: var(--surface-hover);
  }
  .copied {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    color: var(--success);
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    white-space: nowrap;
  }
  .out {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 10px 0 8px;
    border-radius: var(--radius-md);
    border: 1px solid var(--line);
    background: var(--surface);
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    color: var(--text);
    white-space: nowrap;
    box-sizing: border-box;
  }
  .out > :global(svg) {
    color: var(--text-secondary);
  }
  .out.ok {
    border-color: color-mix(in srgb, var(--success) 35%, var(--line));
  }
  .out.no {
    border-color: color-mix(in srgb, var(--danger) 35%, var(--line));
    background: var(--danger-soft);
  }
  .out .mk {
    margin-left: auto;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--surface);
  }
  .out .mk.ok {
    background: var(--success);
  }
  .out .mk.no {
    background: var(--danger);
  }
  .out .adm {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-left: 6px;
    color: var(--text-secondary);
    font-weight: normal;
  }
  .rows {
    display: grid;
    grid-template-columns: 116px 1fr auto;
    gap: var(--space-1) var(--space-3);
    margin: 0;
  }
  .rows dt {
    color: var(--text-tertiary);
  }
  .rows dd {
    margin: 0;
    color: var(--text);
  }
  .rows dd.ok {
    color: var(--success);
    font-weight: var(--weight-strong);
  }
  .rows dd.no {
    color: var(--danger);
    font-weight: var(--weight-strong);
  }
  .foot-hint {
    margin-right: auto;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .actions > .link {
    margin-right: auto;
  }
  button :global(svg),
  .open :global(svg) {
    margin-left: 4px;
  }
  .open {
    display: inline-flex;
    align-items: center;
    text-decoration: none;
  }
  /* The first-run card (mockup onb-account-microsoft). */
  .oauth-card {
    box-sizing: border-box;
    width: 460px;
    max-width: calc(100vw - 32px);
    margin: 4rem auto;
    padding: var(--space-6) var(--space-7) var(--space-7);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    position: relative;
  }
  .oauth-card h1 {
    margin: 0 0 var(--space-1);
    font-size: var(--text-2xl);
    font-weight: var(--weight-strong);
  }
  .oauth-card .sub {
    margin: 0;
    color: var(--text-secondary);
  }
  .oauth-card .back {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }
  .oauth-card .back :global(svg) {
    margin: 0;
  }
  .mini {
    display: grid;
    grid-template-columns: 90px 1fr;
    gap: 4px 10px;
    margin: 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    font-size: var(--text-sm);
  }
  .mini b {
    grid-column: 1 / -1;
    display: flex;
    gap: 8px;
    align-items: center;
    color: var(--text);
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
  }
  .mini b :global(svg) {
    color: var(--success);
  }
  .mini dt {
    color: var(--text-tertiary);
  }
  .mini dd {
    margin: 0;
    color: var(--text);
  }
  .big {
    justify-content: center;
    min-height: 38px;
    display: inline-flex;
    align-items: center;
  }
  .next {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .next :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: var(--space-3);
  }
</style>
