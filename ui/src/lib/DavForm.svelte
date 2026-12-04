<script lang="ts">
  // Add account › Calendars and contacts (card p5-15, D83, slice 1; design
  // reference `settings-add-account-start`, `settings-add-account-dav` and
  // `settings-dav-states`). Step 1 takes an address, or a server URL and a
  // user name; discovery sends no password. Step 2 shows the hosts found and
  // asks for the password, which goes only to those hosts after Add. When the
  // address is one of the user's mail accounts, the new account is paired
  // with it (slice 3) and uses its password unless the user clears the box.
  // With a server URL, "Show under" picks the mail account to pair with
  // (card ux-82, `settings-add-account-dav-manual-pair`): the one whose
  // address is the user name, as it is typed, until the user chooses; the
  // password box then starts cleared.
  import type { Snippet } from "svelte";
  import type { Account, CoreBridge, DavDiscovery } from "../bridge";
  import { BridgeError } from "../bridge";
  import { domainOf, foundHosts, hostList, lookedLines, mailChoices, pairingFor, showUnderFor, showUnderHint, urlProblem, viaText } from "./dav";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";

  let {
    bridge,
    accounts = [],
    lead,
    onadded,
    oncancel,
    onsubscribe,
  }: {
    bridge: CoreBridge;
    /** The user's accounts, to pair the new one with the mail account of the same address. */
    accounts?: Account[];
    /** What to add (the kind cards), shown on step 1. */
    lead?: Snippet;
    onadded: (account: Account) => void;
    oncancel: () => void;
    /** Google: switch to Calendar subscription. */
    onsubscribe?: () => void;
  } = $props();

  let address = $state("");
  let manual = $state(false);
  let url = $state("");
  let username = $state("");
  let password = $state("");
  let phase = $state<"form" | "searching" | "result">("form");
  let found = $state<DavDiscovery | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let passwordRefused = $state(false);
  /** Bumped to forget a search the user cancelled. */
  let search = 0;

  const urlError = $derived(manual ? urlProblem(url) : null);
  /** The user's own choice under "Show under" (an account id, or `null` for None); `undefined` until they make one. */
  let underChosen = $state<number | null | undefined>(undefined);
  const underChoices = $derived(mailChoices(username, accounts));
  /** "Show under" on the server URL path: the user's choice, else the mail account whose address is the user name. */
  const under = $derived(
    underChosen === undefined ? (showUnderFor(username, accounts)?.id ?? null) : underChosen,
  );
  /** The mail account the new account is paired with: of the address typed (`settings-add-account-dav`), or chosen under "Show under". */
  const pair = $derived(manual ? (underChoices.find((c) => c.account.id === under)?.account ?? null) : pairingFor(address, accounts));
  /** The mail account's password can be shared: it has one (not a browser sign-in). */
  const sharable = $derived(pair !== null && pair.signIn !== "oauth");
  let same = $state(true);
  /** Create "Calendar" and "Contacts" where the server has none (`settings-add-account-dav-empty`, card ux-80). */
  let createMissing = $state(true);
  const asksPassword = $derived(!sharable || !same);
  const hosts = $derived(found ? foundHosts(found) : []);
  /** The address the account is for: the user name when a URL was entered. */
  const who = $derived(manual ? username.trim() : address.trim());
  const canContinue = $derived(manual ? url.trim() !== "" && urlError === null && username.trim() !== "" : /.+@.+\..+/.test(address.trim()));

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  async function find() {
    if (!canContinue || phase === "searching") return;
    const mine = ++search;
    phase = "searching";
    error = null;
    try {
      const d = await bridge.discoverDav(who, manual ? url.trim() : null);
      if (mine !== search) return;
      found = d;
      phase = "result";
    } catch (e) {
      if (mine !== search) return;
      error = message(e);
      phase = "form";
    }
  }

  function cancelSearch() {
    search++;
    phase = "form";
  }

  function change() {
    found = null;
    password = "";
    // Ticked on the address path; a server entered by hand often has a password of its own.
    same = !manual;
    error = null;
    passwordRefused = false;
    phase = "form";
  }

  function enterUrl() {
    manual = true;
    if (!username && address) username = address;
    change();
  }

  function useAddress() {
    manual = false;
    if (!address && username.includes("@")) address = username;
    change();
  }

  async function add() {
    if (!found || busy || (asksPassword && password === "")) return;
    busy = true;
    error = null;
    passwordRefused = false;
    try {
      const account = await bridge.addDavAccount({
        address: who,
        url: manual ? url.trim() : null,
        hosts,
        username: manual ? username.trim() : null,
        password: asksPassword ? password : "",
        pairedWith: pair?.id ?? null,
        samePassword: sharable && same,
        createMissing,
      });
      onadded(account);
    } catch (e) {
      error = message(e);
      passwordRefused = e instanceof BridgeError && e.kind === "auth";
      // The mail account's password was refused: ask for one (`settings-dav-found-refused`).
      if (passwordRefused && pair && same) same = false;
    } finally {
      busy = false;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (phase === "form") void find();
    else if (phase === "result" && found?.status === "found") void add();
  }

  function focusOnMount(node: HTMLElement) {
    node.focus();
  }
</script>

{#if phase === "result" && found?.status === "found"}
  <Sheet
    icon="calendar"
    step="Add account · step 2 of 2"
    title="Connect to your calendars and contacts"
    hint={manual ? "We looked for calendars and contacts at the server you entered." : "We looked up the server from your email address."}
    onclose={oncancel}
    onsubmit={submit}
  >
    <div class="fld">
      <span class="label">{manual ? "Server URL" : "Email address"}</span>
      <div class="addr" data-dav-address>
        <span>{manual ? url.trim() : address.trim()}</span>
        <button type="button" class="link" onclick={change} disabled={busy}>Change</button>
      </div>
    </div>
    <section class="found" aria-label="Server found" data-dav-found>
      <div class="found-head">
        <span class="ok" aria-hidden="true"><Icon name="check" size={14} /></span>
        <div>
          <strong>Found on {hostList(hosts)}</strong>
          <small>{viaText(found.via, found.domain, found.mailHost)}</small>
        </div>
      </div>
      <dl>
        {#if found.calHost}<dt>Calendars</dt><dd>{found.calHost}</dd>{/if}
        {#if found.cardHost}<dt>Contacts</dt><dd>{found.cardHost}</dd>{/if}
        <dt>Connection</dt><dd>Encrypted (HTTPS)</dd>
      </dl>
    </section>
    <label class="opt create" data-dav-create-missing>
      <input type="checkbox" bind:checked={createMissing} disabled={busy} />
      <span
        >Create a calendar and an address book if the server has none<small>Named "Calendar" and "Contacts". You can rename them later.</small></span
      >
    </label>
    {#if pair}
      <p class="paired" data-dav-paired={pair.id}>
        <Icon name="link" size={14} /><span>Paired with <b>{pair.name}</b> ({pair.username}): shown under it in Calendar and Contacts.</span>
      </p>
    {/if}
    {#if pair && sharable}
      <label class="opt">
        <input
          type="checkbox"
          bind:checked={same}
          disabled={busy}
          onchange={() => {
            password = "";
            passwordRefused = false;
          }}
          data-dav-same-password
        />
        <span>Use the same password as {pair.name}</span>
      </label>
    {/if}
    {#if asksPassword}
    <label class="fld">
      Password for {hostList(hosts)}
      <input
        type="password"
        bind:value={password}
        autocomplete="current-password"
        spellcheck="false"
        required
        disabled={busy}
        class:invalid={passwordRefused}
        aria-invalid={passwordRefused}
        oninput={() => (passwordRefused = false)}
        data-dav-password
        use:focusOnMount
      />
    </label>
    {/if}
    <p class="key"><Icon name="lock" size={12} /> NoMailer sends the password only to {hostList(hosts)}, after you choose Add.</p>
    {#if error}
      <div class="res bad" role="alert" data-dav-error>
        <span class="c" aria-hidden="true"><Icon name="close" size={12} /></span>
        <div><b>{error}</b></div>
      </div>
    {/if}
    {#snippet footer()}
      {#if !manual}<button type="button" class="link start" onclick={enterUrl} disabled={busy}>Enter a server URL…</button>{/if}
      <button type="button" onclick={oncancel} disabled={busy}>Cancel</button>
      <button type="submit" class="primary" disabled={busy || (asksPassword && password === "")}>{busy ? "Adding…" : "Add"}</button>
    {/snippet}
  </Sheet>
{:else if phase === "result" && found}
  <Sheet icon="calendar" step="Add account · calendars and contacts" title="Add an account" onclose={oncancel}>
    {#if found.status === "google"}
      <div class="res" role="status" data-dav-google>
        <span class="c info" aria-hidden="true"><Icon name="info" size={12} /></span>
        <div>
          <b>Google calendars need Sign in with Google</b>
          <small>NoMailer doesn't offer that yet. You can still show a Google calendar, read-only, by subscribing to its secret address.</small>
        </div>
      </div>
    {:else}
      <div class="res" role="status" data-dav-none>
        <span class="c info" aria-hidden="true"><Icon name="info" size={12} /></span>
        <div>
          <b>This server offers no calendars or contacts.</b>
          <small>NoMailer found none for {who}. If your provider gave you an address for them, enter it yourself.</small>
        </div>
        <div class="where">
          <b>Where NoMailer looked</b>
          {#each lookedLines(found) as line, i (i)}
            {#if line.startsWith("https://")}<code>{line}</code>{:else}<span>{line}</span>{/if}
          {/each}
        </div>
      </div>
    {/if}
    {#snippet footer()}
      {#if found?.status === "google"}
        <button type="button" onclick={oncancel}>Not now</button>
        {#if onsubscribe}<button type="button" class="primary" onclick={onsubscribe}>Subscribe to a calendar…</button>{/if}
      {:else}
        <button type="button" class="link start" onclick={enterUrl}>Enter a server address…</button>
        <button type="button" class="primary" onclick={() => void find()}>Search again</button>
      {/if}
    {/snippet}
  </Sheet>
{:else}
  <Sheet
    icon="user"
    step="Add account · step 1 of 2"
    title="Add an account"
    hint="Choose what to add, then enter your address."
    onclose={oncancel}
    onsubmit={submit}
  >
    {@render lead?.()}
    {#if phase === "searching"}
      <p class="searching" role="status" data-dav-searching>
        <span class="spin" aria-hidden="true"><Icon name="sync" size={13} /></span>
        <span>Looking for calendars and contacts…<small>{manual ? url.trim() : domainOf(address)}</small></span>
      </p>
    {:else if manual}
      <label class="fld">
        Server URL
        <input
          type="url"
          inputmode="url"
          autocomplete="off"
          spellcheck="false"
          placeholder="https://"
          bind:value={url}
          class:invalid={urlError !== null}
          aria-invalid={urlError !== null}
          data-dav-url
          use:focusOnMount
        />
        {#if urlError}<span class="hint err" role="alert">{urlError}</span>{/if}
      </label>
      <label class="fld">
        User name
        <input type="text" autocomplete="username" spellcheck="false" bind:value={username} data-dav-username />
      </label>
      {#if underChoices.length > 0}
        <label class="fld">
          Show under
          <select
            value={under === null ? "" : String(under)}
            onchange={(e) => (underChosen = e.currentTarget.value === "" ? null : Number(e.currentTarget.value))}
            data-dav-show-under
          >
            {#each underChoices as c (c.account.id)}
              <option value={String(c.account.id)}>{c.account.name} · {c.account.username}</option>
            {/each}
            <option value="">None (separate account)</option>
          </select>
          {#if pair}<span class="hint" data-dav-show-under-hint>{showUnderHint(pair, username)}</span>{/if}
        </label>
      {/if}
    {:else}
      <label class="fld">
        Email address
        <input type="email" autocomplete="email" spellcheck="false" bind:value={address} data-dav-email use:focusOnMount />
        <span class="hint">NoMailer looks up the server from the address. It sends no password yet.</span>
      </label>
    {/if}
    {#if error}<p role="alert" class="error">{error}</p>{/if}
    {#snippet footer()}
      {#if phase === "searching"}
        <button type="button" onclick={cancelSearch}>Cancel</button>
      {:else}
        {#if manual}
          <button type="button" class="link start" onclick={useAddress}>Use an email address…</button>
        {:else}
          <button type="button" class="link start" onclick={enterUrl}>Enter a server URL…</button>
        {/if}
        <button type="button" onclick={oncancel}>Cancel</button>
        <button type="submit" class="primary" disabled={!canContinue}>Continue</button>
      {/if}
    {/snippet}
  </Sheet>
{/if}

<style>
  .fld {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  .label {
    font-size: var(--text-md);
  }
  .hint {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .hint.err,
  .error {
    color: var(--danger);
    margin: 0;
    font-size: var(--text-sm);
  }
  input.invalid {
    border-color: var(--danger);
  }
  .addr {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: 7px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
  }
  .addr span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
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
    overflow-wrap: anywhere;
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
    overflow-wrap: anywhere;
  }
  .key {
    margin: 0;
    display: flex;
    gap: var(--space-2);
    align-items: center;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .res {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--space-1) var(--space-3);
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .res.bad {
    border-color: color-mix(in srgb, var(--danger) 40%, var(--line));
    background: color-mix(in srgb, var(--danger) 6%, var(--surface));
  }
  .res .c {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: var(--radius-full);
    background: color-mix(in srgb, var(--danger) 14%, var(--surface));
    color: var(--danger);
  }
  .res .c.info {
    background: var(--surface-sunken);
    color: var(--text-secondary);
  }
  .res b {
    display: block;
    font-weight: var(--weight-strong);
  }
  .res small {
    display: block;
    margin-top: 2px;
    font-size: var(--text-sm);
    color: var(--text-secondary);
    line-height: 1.45;
  }
  .where {
    grid-column: 1 / -1;
    display: grid;
    gap: 2px;
    margin: var(--space-2) calc(-1 * var(--space-4)) calc(-1 * var(--space-3));
    padding: var(--space-2) var(--space-4) var(--space-3) calc(var(--space-4) + 22px + var(--space-3));
    border-top: 1px solid var(--line);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .where code {
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }
  .searching {
    margin: 0;
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  .searching small {
    display: block;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .spin {
    display: inline-grid;
    margin-top: 2px;
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
  .start {
    margin-right: auto;
  }
  .paired {
    margin: 0;
    display: flex;
    gap: var(--space-2);
    align-items: center;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .paired :global(svg) {
    color: var(--accent);
    flex: none;
  }
  .paired b {
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .opt {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    font-size: var(--text-md);
  }
  .opt.create {
    align-items: flex-start;
  }
  .opt.create input {
    margin-top: 3px;
  }
  .opt.create small {
    display: block;
    margin-top: 2px;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
</style>
