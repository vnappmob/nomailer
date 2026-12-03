<script lang="ts">
  /**
   * The Server tab of Account details for an account that signs in on its
   * provider's page (card ux-62, D84): the Sign-in group with Sign in
   * again…, the provider's servers read-only, and no Test, Save, Check
   * against published settings or protocol switch. A refused sign-in shows
   * the expired diagram; Sign in again… opens the browser through the
   * bridge and waits in the sheet. Mockups `settings-acct-sheet-server-microsoft`,
   * `-signin-error-microsoft` and `-signin-microsoft-waiting`.
   */
  import { onDestroy, onMount, tick } from "svelte";
  import type { Account, ConnectionSettings, CoreBridge, OAuthProblem, ServerFields } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import OAuthDiagram from "../lib/OAuthDiagram.svelte";
  import OAuthError from "../lib/OAuthError.svelte";
  import { KIND_LABEL } from "../lib/accountSettings";
  import { problemView, providerOf, type ErrorView } from "../lib/oauthSignIn";

  let {
    bridge,
    account,
    signInError = null,
    onsigned,
    ondone,
  }: {
    bridge: CoreBridge;
    account: Account;
    /** The account cannot sign in: the sheet was opened for that. */
    signInError?: string | null;
    /** Signed in again: the account list is read again and the main window told. */
    onsigned: () => void;
    ondone: () => void;
  } = $props();

  let stored = $state<ConnectionSettings | null>(null);
  let phase = $state<"idle" | "waiting" | "checking">("idle");
  let problem = $state<ErrorView | null>(null);
  let timedOut = $state(false);
  let fixed = $state(false);
  let run = 0;
  let root = $state<HTMLElement | null>(null);

  let profile = $derived(account.signInProfile);
  let provider = $derived(providerOf(profile));
  let expired = $derived(signInError !== null && !fixed);
  let failing = $derived(expired || problem !== null);

  onMount(async () => {
    try {
      stored = (await bridge.accountSettings(account.id)).settings;
    } catch {
      stored = null;
    }
    if (expired) setTimeout(() => void focus("[data-sign-in-again]"), 0);
  });

  onDestroy(() => {
    // Closing the sheet while the browser is open cancels the sign-in.
    if (phase !== "idle") void bridge.cancelOAuthSignIn().catch(() => undefined);
  });

  async function focus(selector: string) {
    await tick();
    root?.parentElement?.querySelector<HTMLElement>(selector)?.focus();
  }

  function line(s: ServerFields | null | undefined): string {
    return s ? `${s.host} · ${s.port} · ${s.security === "starttls" ? "STARTTLS" : "SSL/TLS"}` : "";
  }

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function show(p: OAuthProblem) {
    phase = "idle";
    const view = problemView(p, profile, false);
    if (view.kind === "timeout") {
      timedOut = true;
      problem = null;
    } else if (view.kind === "admin") {
      problem = {
        icon: "close",
        title: `${provider} didn't let NoMailer in yet.`,
        text: `Your admin must approve NoMailer once. Send them this link: ${view.consentUrl}`,
        primary: "retry",
        primaryLabel: "Try again",
      };
    } else if (view.kind === "smtp_off") {
      problem = {
        icon: "close",
        title: "Sending is turned off by your organization.",
        text: "Your mailbox opened, but your admin turned off sending from mail apps. Nothing was changed.",
        serverSays: view.serverSays,
        primary: "retry",
        primaryLabel: "Try again",
      };
    } else {
      problem = view.error;
    }
    void focus("[data-sign-in-again-foot]");
  }

  async function signInAgain() {
    if (phase !== "idle") return;
    const mine = ++run;
    problem = null;
    timedOut = false;
    phase = "waiting";
    void focus("[data-oauth-reopen]");
    try {
      await bridge.startOAuthSignIn({ accountId: account.id });
      const step = await bridge.waitOAuthSignIn();
      if (mine !== run) return;
      if (!step.ok) return show(step.problem);
      phase = "checking";
      const done = await bridge.finishOAuthSignIn();
      if (mine !== run) return;
      if (!done.ok) return show(done.problem);
      phase = "idle";
      fixed = true;
      onsigned();
      void focus("[data-details-done]");
    } catch (e) {
      if (mine === run) show({ kind: "other", message: message(e) });
    }
  }

  function stop() {
    run++;
    void bridge.cancelOAuthSignIn().catch(() => undefined);
    phase = "idle";
    void focus("[data-sign-in-again]");
  }

  function reopen() {
    void bridge.reopenOAuthSignIn().catch((e: unknown) => {
      run++;
      show({ kind: "other", message: message(e) });
    });
  }

  /** Escape while waiting is Cancel, not a close of the sheet. */
  function keys(e: KeyboardEvent) {
    if (e.key === "Escape" && phase !== "idle") {
      e.preventDefault();
      e.stopPropagation();
      stop();
    }
  }
</script>

<svelte:window onkeydowncapture={keys} />

<div class="as-server" bind:this={root} data-oauth-server={account.id}>
  <div class="as-body">
    <div class="as-scroll">
      <div class="sum" data-server-summary>
        <Icon name="globe" />
        <div>
          <b>{KIND_LABEL[stored?.kind ?? "imap"]}{profile ? ` · ${profile.serviceName}` : ""}</b>
          <small>{account.calendar || account.contacts ? "Mail, calendars and contacts." : "Mail only."}</small>
        </div>
      </div>
      <div class="af">
        <div class="af-g" role="group" aria-labelledby="as-signin" data-signin-group>
          <div class="af-h" id="as-signin">Sign-in</div>
          <div class="af-l">Signs in with</div>
          <div class="af-c"><span class="af-v">{provider} · {account.username}</span></div>
          <div class="af-l">Status</div>
          <div class="af-c">
            <span class="af-v" data-signin-status>
              {#if phase !== "idle"}
                <span class="st"><span class="spin-icon"><Icon name="sync" size={14} /></span>Waiting for your browser…</span>
              {:else if failing}
                <span class="st bad"><i></i>Can't sign in</span>
              {:else}
                <span class="st ok"><i></i>Signed in</span>
              {/if}
            </span>
          </div>
          <div class="af-l"></div>
          <div class="af-c">
            <span class="af-v"
              ><button
                type="button"
                class="again"
                data-sign-in-again
                disabled={phase !== "idle"}
                onclick={() => void signInAgain()}>Sign in again…<Icon name="external" size={12} /></button
              ></span
            >
            <span class="af-help"
              >{failing || phase !== "idle"
                ? `Opens ${provider}'s page in your browser.`
                : `Opens ${provider}'s page in your browser. Use it after a password change, or to sign in with another ${provider} account.`}</span
            >
          </div>
        </div>
        <div class="af-g">
          <div class="af-l">Server type</div>
          <div class="af-c"><span class="af-v">{KIND_LABEL[stored?.kind ?? "imap"]}</span></div>
        </div>
        {#if stored?.incoming}
          <div class="af-g" role="group" aria-labelledby="as-incoming">
            <div class="af-h" id="as-incoming">Incoming (IMAP)</div>
            <div class="af-l">Server</div>
            <div class="af-c"><span class="af-v" data-server-line="incoming">{line(stored.incoming)}</span></div>
          </div>
        {/if}
        {#if stored?.outgoing}
          <div class="af-g" role="group" aria-labelledby="as-outgoing">
            <div class="af-h" id="as-outgoing">Outgoing (SMTP)</div>
            <div class="af-l">Server</div>
            <div class="af-c"><span class="af-v" data-server-line="outgoing">{line(stored.outgoing)}</span></div>
            <div class="af-l">Sending address</div>
            <div class="af-c"><span class="af-v">{stored.email || account.username}</span></div>
            {#if account.sendingOff}
              <div class="af-l">Sending</div>
              <div class="af-c"><span class="af-v off" data-sending-off>Turned off by your organization</span></div>
            {/if}
          </div>
        {/if}
        <div class="af-g">
          <div class="af-l"></div>
          <div class="af-c">
            <span class="af-help" data-oauth-servers-note
              >These are {provider}'s servers. They can't be changed for an account that signs in with {provider}.</span
            >
          </div>
        </div>
      </div>
    </div>

    {#if phase !== "idle"}
      <div class="pin">
        <div class="wait" role="status" data-oauth-waiting>
          <span class="spin-icon"><Icon name="sync" size={18} /></span>
          {#if phase === "checking"}
            <span><b>Checking your mailbox…</b> {provider} signed you in.</span>
          {:else}
            <span><b>Continue in your browser.</b> Sign in to {provider} as {account.username}. This sheet updates when you're done.</span>
          {/if}
        </div>
      </div>
    {:else if problem}
      <div class="pin"><OAuthError {bridge} error={problem} incoming={stored?.incoming ? line(stored.incoming) : null} /></div>
    {:else if expired}
      <div class="pin">
        <OAuthDiagram
          tone="bad"
          nodes={[
            { icon: "computer", label: "Mail kept here", state: "done", badge: "ok" },
            { icon: "lock", label: `${provider} sign-in`, state: "bad", badge: "no", chip: { tone: "no", text: "Expired" } },
          ]}
          arrows={["cut"]}
          caption="Sign in again to keep {account.name} syncing. Nothing is lost."
          whyTitle="Why?"
        >
          {#if timedOut}<p class="timeout" role="status">The sign-in page wasn't completed.</p>{/if}
          {#snippet why()}
            <p>{provider} doesn't say why. It is usually one of these:</p>
            <ul>
              <li>You changed your password.</li>
              <li>Your admin signed you out.</li>
              <li>You haven't used NoMailer with this account for 90 days.</li>
            </ul>
            <p>Mail on this computer and the Outbox are kept; waiting messages are sent once you're signed in.</p>
          {/snippet}
        </OAuthDiagram>
      </div>
    {:else if timedOut}
      <div class="pin"><p class="timeout" role="status">The sign-in page wasn't completed. Try again.</p></div>
    {:else if fixed}
      <div class="pin">
        <div class="done" role="status" data-settings-note>
          <span class="c" aria-hidden="true"><Icon name="check" size={14} /></span>
          <b>Signed in. {account.name} is syncing again.</b>
        </div>
      </div>
    {/if}
  </div>

  {#if phase === "waiting"}
    <div class="as-foot">
      <span class="as-hint">Waiting for {provider}…</span>
      <button type="button" data-oauth-reopen onclick={reopen}>Open the page again<Icon name="external" size={12} /></button>
      <button type="button" data-oauth-cancel onclick={stop}>Cancel</button>
    </div>
  {:else if phase === "checking"}
    <div class="as-foot">
      <span class="as-hint">This takes a few seconds.</span>
      <button type="button" data-oauth-cancel onclick={stop}>Cancel</button>
    </div>
  {:else if failing}
    <div class="as-foot">
      <span class="as-hint">Signing in again opens your browser.</span>
      <button type="button" data-details-done onclick={ondone}>Done</button>
      <button type="button" class="primary" data-sign-in-again-foot onclick={() => void signInAgain()}
        >Sign in again…<Icon name="external" size={12} /></button
      >
    </div>
  {:else}
    <div class="as-foot">
      <span class="as-hint">Changes on this tab are saved as you make them.</span>
      <button type="button" class="primary" data-details-done onclick={ondone}>Done</button>
    </div>
  {/if}
</div>

<style>
  .as-server {
    display: contents;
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
  .sum ~ .af {
    margin-top: var(--space-2);
  }
  .st {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-weight: var(--weight-strong);
  }
  .st i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }
  .st.ok {
    color: var(--success);
  }
  .st.bad {
    color: var(--danger);
  }
  .off {
    color: var(--sun-text);
  }
  .again :global(svg),
  .as-foot :global(svg) {
    margin-left: 2px;
  }
  .again {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .pin {
    flex: none;
    padding: var(--space-2) var(--space-5) var(--space-3);
    border-top: 1px solid var(--line);
    background: var(--surface-raised, var(--surface));
    box-shadow: 0 -6px 12px -8px color-mix(in srgb, var(--text) 30%, transparent);
    max-height: 60%;
    overflow: auto;
  }
  .wait {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text);
    font-size: var(--text-md);
  }
  .wait b {
    font-weight: var(--weight-strong);
  }
  .timeout {
    margin: 0;
    padding: 0 16px 10px;
    text-align: center;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .pin > .timeout {
    padding: 4px 0;
  }
  .done {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
  }
  .done .c {
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-full);
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .done b {
    font-weight: var(--weight-strong);
  }
</style>
