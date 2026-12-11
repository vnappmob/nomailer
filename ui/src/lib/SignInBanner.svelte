<script lang="ts">
  import { onDestroy } from "svelte";
  import type { CoreBridge, OAuthProblem, SignInProfile } from "../bridge";
  import Icon from "./Icon.svelte";
  import { bannerTitle, problemView, providerOf, TIMEOUT_LINE } from "./oauthSignIn";

  let {
    accountName,
    username,
    server = false,
    onupdate,
    onserversettings,
    onreport,
    oauth = null,
  }: {
    accountName: string;
    username: string;
    /** The account signs in through the server (OAuth in the web client), not with a password. */
    server?: boolean;
    /** Opens the account's password field in Settings. */
    onupdate: () => void;
    /** Opens "Change account settings" in Settings (card ux-41); absent where the shell has none. */
    onserversettings?: () => void;
    /** "Report this problem" (card ux-127): Report a problem with this sign-in chosen in About. */
    onreport?: () => void;
    /**
     * The account signs in on its provider's page (card ux-62): Sign in
     * again… opens the browser at once and the card waits for it. `ondetails`
     * opens Account details; `onsigned` runs after a sign-in that worked.
     */
    oauth?: {
      bridge: CoreBridge;
      accountId: number;
      profile: SignInProfile | null | undefined;
      ondetails: () => void;
      onsigned: () => void;
    } | null;
  } = $props();

  let phase = $state<"idle" | "waiting" | "checking">("idle");
  /** One short line of what went wrong with the last attempt. */
  let problemLine = $state<string | null>(null);
  let run = 0;
  let provider = $derived(providerOf(oauth?.profile));

  onDestroy(() => {
    if (phase !== "idle") void oauth?.bridge.cancelOAuthSignIn().catch(() => undefined);
  });

  function show(p: OAuthProblem) {
    phase = "idle";
    const view = problemView(p, oauth?.profile, false);
    problemLine =
      view.kind === "timeout"
        ? TIMEOUT_LINE
        : view.kind === "admin"
          ? `${provider} didn't let NoMailer in yet: your admin must approve it.`
          : view.kind === "smtp_off"
            ? "Sending is turned off by your organization."
            : view.error.title;
  }

  async function signIn() {
    if (!oauth || phase !== "idle") return;
    const { bridge, accountId } = oauth;
    const mine = ++run;
    problemLine = null;
    phase = "waiting";
    try {
      await bridge.startOAuthSignIn({ accountId });
      const step = await bridge.waitOAuthSignIn();
      if (mine !== run) return;
      if (!step.ok) return show(step.problem);
      phase = "checking";
      const done = await bridge.finishOAuthSignIn();
      if (mine !== run) return;
      if (!done.ok) return show(done.problem);
      phase = "idle";
      oauth.onsigned();
    } catch (e) {
      if (mine === run) show({ kind: "other", message: e instanceof Error ? e.message : String(e) });
    }
  }

  function cancel() {
    run++;
    phase = "idle";
    void oauth?.bridge.cancelOAuthSignIn().catch(() => undefined);
  }

  function reopen() {
    void oauth?.bridge.reopenOAuthSignIn().catch((e: unknown) => {
      run++;
      show({ kind: "other", message: e instanceof Error ? e.message : String(e) });
    });
  }
</script>

{#if oauth && phase !== "idle"}
  <!-- Waiting for the browser (mockup "mail-error-microsoft", the lower card). -->
  <div class="signin-banner waiting" role="status" data-oauth-banner="waiting">
    <span class="badge" aria-hidden="true"><span class="spin-icon"><Icon name="sync" /></span></span>
    <div class="text">
      <p class="title">{phase === "checking" ? "Checking your mailbox…" : "Continue in your browser…"}</p>
      <p>Sign in to {provider}. This message goes away when you're done.</p>
    </div>
    {#if phase === "waiting"}
      <button onclick={reopen}>Open the page again<Icon name="external" size={12} /></button>
    {/if}
    <button class="quiet" onclick={cancel}>Cancel</button>
  </div>
{:else if oauth}
  <!-- The provider refused to renew the sign-in (mockup "mail-error-microsoft"). -->
  <div class="signin-banner" role="alert" data-oauth-banner="expired">
    <span class="badge" aria-hidden="true"><Icon name="lock" /></span>
    <div class="text">
      <p class="title">{bannerTitle(accountName, oauth.profile)}</p>
      <p>
        {#if problemLine}<span class="problem" data-oauth-banner-problem>{problemLine}</span>{/if}
        {accountName} is not syncing. Your changes are kept and sent once you sign in.
        <button class="link" onclick={oauth.ondetails}>Account details…</button>{#if onreport}<span class="sep" aria-hidden="true"> · </span><button class="link" onclick={onreport} data-report-this>Report this problem</button>{/if}
      </p>
    </div>
    <button class="primary" onclick={() => void signIn()}>Sign in again…<Icon name="external" size={12} /></button>
  </div>
{:else}

<!-- The server refused the account's password (mockup "mail-error"). -->
<div class="signin-banner" role="alert">
  <span class="badge" aria-hidden="true"><Icon name="lock" /></span>
  <div class="text">
    {#if server}
      <p class="title">Sign in again as <span class="selectable">{username}</span>.</p>
    {:else}
      <p class="title">The server rejected the password for <span class="selectable">{username}</span>.</p>
    {/if}
    {#if server}
      <p>{accountName} is not syncing: the server no longer accepts this tab's sign-in.</p>
    {:else}
      <p>{accountName} is not syncing. Your changes are kept and sent once the server accepts the password again.{#if onreport}{" "}<button class="link" onclick={onreport} data-report-this>Report this problem</button>{/if}</p>
    {/if}
  </div>
  {#if onserversettings && !server}
    <button onclick={onserversettings}>Check server settings…</button>
  {/if}
  <button class="primary" onclick={onupdate}>{server ? "Sign in again…" : "Update password…"}</button>
</div>
{/if}

<style>
  .signin-banner {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    margin: var(--space-4) var(--space-5) 0;
    padding: var(--space-4) var(--space-5);
    border: 1px solid color-mix(in srgb, var(--danger) 35%, var(--danger-soft));
    border-radius: var(--radius-md);
    background: var(--danger-soft);
    color: var(--text);
    font-size: var(--text-md);
  }
  .badge {
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-full);
    background: var(--surface);
    color: var(--danger);
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  p {
    margin: 0;
    color: var(--text-secondary);
  }
  .title {
    margin-bottom: var(--space-1);
    color: var(--danger);
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  button {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  .waiting {
    background: var(--surface-sunken);
    border-color: var(--line);
  }
  .waiting .title {
    color: var(--text);
  }
  .waiting .badge {
    color: var(--accent);
  }
  .problem {
    display: block;
    color: var(--danger);
  }
  .link {
    display: inline;
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--accent);
    font-weight: var(--weight-strong);
  }
</style>
