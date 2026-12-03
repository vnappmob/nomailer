<script lang="ts">
  // The offer to add the calendars and contacts found for a mail account
  // (card p5-15, D83, slice 3; design reference `settings-dav-found`,
  // `settings-dav-found-password`, `settings-dav-found-refused`, the inline
  // form of `settings-acct-sheet-general-dav-find` and the block of
  // `onb-syncing-dav`). "Use the same password" copies the mail account's
  // password into the new account's own Keychain item; unticked, a password
  // field appears. The password goes only to the hosts shown, after Add.
  import type { Account, CoreBridge, DavDiscovery } from "../bridge";
  import { BridgeError } from "../bridge";
  import { foundHosts, hostList, offerTitle, viaText } from "./dav";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";

  let {
    bridge,
    mail,
    found,
    mode,
    onadded,
    onnotnow,
  }: {
    bridge: CoreBridge;
    /** The mail account the servers were found for. */
    mail: Account;
    found: DavDiscovery;
    /** `sheet` after adding a mail account in Settings, `inline` in Account details, `card` on the first run. */
    mode: "sheet" | "inline" | "card";
    onadded: (account: Account) => void;
    onnotnow: () => void;
  } = $props();

  const hosts = $derived(foundHosts(found));
  const appPassword = $derived(mail.signInProfile?.method === "app_password");
  const word = $derived(appPassword ? "app password" : "password");
  let same = $state(true);
  let password = $state("");
  let busy = $state(false);
  let refused = $state<string | null>(null);
  let error = $state<string | null>(null);
  let field = $state<HTMLInputElement | null>(null);

  function untick() {
    same = false;
    queueMicrotask(() => field?.focus());
  }

  async function add() {
    if (busy || (!same && password === "")) return;
    busy = true;
    error = null;
    refused = null;
    try {
      const account = await bridge.addDavAccount({
        address: mail.username,
        url: null,
        hosts,
        username: null,
        password: same ? "" : password,
        pairedWith: mail.id,
        samePassword: same,
      });
      onadded(account);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      if (e instanceof BridgeError && e.kind === "auth") {
        // The mail account's password was refused: type one for these hosts.
        refused = message;
        if (same) untick();
        else queueMicrotask(() => field?.select());
      } else {
        error = message;
      }
    } finally {
      busy = false;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    void add();
  }
</script>

{#snippet body()}
  <section class="found" aria-label="Servers found" data-dav-offer-found>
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
{/snippet}

{#snippet sign()}
  <label class="opt">
    <input
      type="checkbox"
      checked={same}
      disabled={busy}
      onchange={(e) => {
        if (e.currentTarget.checked) {
          same = true;
          password = "";
          refused = null;
        } else untick();
      }}
      data-dav-same-password
    />
    <span>Use the same {word} as {mail.username}</span>
  </label>
  {#if !same}
    <label class="fld">
      {appPassword ? "App password" : "Password"} for {hostList(hosts)}
      <input
        type="password"
        bind:this={field}
        bind:value={password}
        autocomplete="current-password"
        spellcheck="false"
        disabled={busy}
        class:invalid={refused !== null}
        aria-invalid={refused !== null}
        oninput={() => (refused = null)}
        data-dav-offer-password
      />
      {#if appPassword}<span class="hint">The app password you use for mail works here too, or create a new one.</span>{/if}
    </label>
  {/if}
  <p class="key"><Icon name="lock" size={12} /> NoMailer sends the password only to {hostList(hosts)}, after you choose Add.</p>
  {#if refused}
    <div class="res bad" role="alert" data-dav-offer-refused>
      <span class="c" aria-hidden="true"><Icon name="close" size={12} /></span>
      <div>
        <b>{hostList(hosts)} refused the password</b>
        <small>It didn't accept the password of {mail.username}. Type the password for {hostList(hosts)}, or choose Not now.</small>
      </div>
    </div>
  {:else if error}
    <div class="res bad" role="alert" data-dav-offer-error>
      <span class="c" aria-hidden="true"><Icon name="close" size={12} /></span>
      <div><b>{error}</b></div>
    </div>
  {/if}
{/snippet}

{#if mode === "sheet"}
  <Sheet
    icon="calendar"
    step="{mail.name} was added"
    title={offerTitle(found)}
    hint="{hostList(hosts)} also keeps calendars and contacts for {mail.username}. Add them to see them next to your mail."
    onclose={onnotnow}
    onsubmit={submit}
  >
    {@render body()}
    {@render sign()}
    {#snippet footer()}
      <span class="later">You can add them later in Account details.</span>
      <button type="button" onclick={onnotnow} disabled={busy}>Not now</button>
      <button type="submit" class="primary" disabled={busy || (!same && password === "")} data-dav-offer-add>{busy ? "Adding…" : "Add"}</button>
    {/snippet}
  </Sheet>
{:else}
  <form class="offer" class:card={mode === "card"} onsubmit={submit} data-dav-offer={mode}>
    {#if mode === "card"}
      <div class="t">
        <Icon name="calendar" size={16} />
        <div>
          <b>{offerTitle(found)} on {hostList(hosts)}</b>
          <small>{viaText(found.via, found.domain, found.mailHost)} Show them next to your mail?</small>
        </div>
      </div>
    {:else}
      {@render body()}
    {/if}
    {@render sign()}
    <div class="acts">
      <button type="button" class:sm={mode === "card"} onclick={onnotnow} disabled={busy}>Not now</button>
      <button type="submit" class="primary" class:sm={mode === "card"} disabled={busy || (!same && password === "")} data-dav-offer-add>{busy ? "Adding…" : "Add"}</button>
    </div>
  </form>
{/if}

<style>
  .offer {
    display: grid;
    gap: var(--space-3);
    max-width: 440px;
  }
  .offer.card {
    max-width: none;
    padding: 12px 14px;
    border: 1px solid var(--accent);
    border-radius: var(--radius-md);
    background: color-mix(in srgb, var(--accent-soft) 40%, var(--surface));
  }
  .t {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    color: var(--accent-soft-text);
  }
  .t > div {
    color: var(--text);
  }
  .t b {
    display: block;
    font-weight: var(--weight-strong);
  }
  .t small {
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .acts {
    display: flex;
    gap: var(--space-2);
    justify-content: flex-end;
  }
  .later {
    margin-right: auto;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .opt {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    font-size: var(--text-md);
  }
  .fld {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  .hint {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  input.invalid {
    border-color: var(--danger);
  }
  .found {
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    overflow: hidden;
    background: var(--surface);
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
    border: 1px solid color-mix(in srgb, var(--danger) 40%, var(--line));
    border-radius: var(--radius-md);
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
</style>
