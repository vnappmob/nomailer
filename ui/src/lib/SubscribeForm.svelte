<script lang="ts">
  import { untrack } from "svelte";
  import type { Account, CoreBridge, SubscriptionPreview } from "../bridge";
  import { ACCOUNT_COLOURS, COLOUR_NAMES } from "./accounts";
  import { eventsText, nearestColour, refreshText } from "./subscriptions";

  /**
   * Subscribing to a published calendar (card l-01, D59), or changing a
   * subscription's address: one field for the address and Subscribe, which
   * fetches it once. The result shows the calendar's name and the number of
   * events; the name and colour can be changed before saving. Nothing is
   * saved until a fetch succeeds. Used by the Calendar module (Add calendar,
   * Subscribe from web…) in a dialog and by Settings, Accounts, inline.
   */
  let {
    bridge,
    dialog = false,
    sheet = false,
    change = null,
    onadded,
    onchanged,
    oncancel,
  }: {
    bridge: CoreBridge;
    /** Shown as a modal dialog rather than inside a page. */
    dialog?: boolean;
    /** Inside a Settings sheet, which carries the title. */
    sheet?: boolean;
    /** The subscription whose address is changed, instead of adding one. */
    change?: Account | null;
    onadded?: (account: Account) => void;
    onchanged?: (preview: SubscriptionPreview) => void;
    oncancel: () => void;
  } = $props();

  let address = $state("");
  let found = $state<SubscriptionPreview | null>(null);
  /** The address `found` was read from; editing it asks for a new fetch. */
  let foundFor = $state("");
  let name = $state("");
  let colour = $state<number | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  const changing = $derived(change !== null);
  const fresh = $derived(found !== null && foundFor === address.trim());

  function errorText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  async function check() {
    const typed = address.trim();
    if (typed === "" || busy) return;
    busy = true;
    error = null;
    try {
      const p = await bridge.previewSubscription(typed);
      found = p;
      foundFor = typed;
      if (!untrack(() => changing)) {
        name = p.name ?? p.host;
        colour = nearestColour(p.colour);
      }
    } catch (e) {
      found = null;
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  async function save() {
    if (busy || !fresh) return;
    busy = true;
    error = null;
    try {
      if (change) {
        const p = await bridge.changeSubscriptionAddress(change.id, address.trim());
        onchanged?.(p);
      } else {
        const a = await bridge.addSubscription(address.trim(), name.trim(), colour);
        onadded?.(a);
      }
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (fresh) void save();
    else void check();
  }

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape" && !busy) {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }

  function focusOnMount(node: HTMLElement) {
    node.focus();
  }
</script>

{#snippet body()}
  <form class="subscribe" class:dialog aria-labelledby="subscribe-title" role={dialog ? "dialog" : undefined} aria-modal={dialog ? "true" : undefined} onsubmit={submit} data-subscribe-form>
    <h2 id="subscribe-title" class:sheet-title={sheet}>{changing ? `Change the address of ${change?.name}` : "Subscribe to a calendar"}</h2>
    <p class="hint">
      {changing
        ? "Paste the calendar's new address. nomailer reads it once before it replaces the old one."
        : "Paste the address of a published calendar (https:// or webcal://). nomailer shows its events read-only and refreshes them in the background. The address is kept in the system keychain, like a password."}
    </p>
    <label for="subscribe-address">Calendar address</label>
    <input
      id="subscribe-address"
      type="url"
      inputmode="url"
      autocomplete="off"
      spellcheck="false"
      placeholder="https://… or webcal://…"
      bind:value={address}
      disabled={busy}
      aria-invalid={error !== null}
      aria-describedby={error ? "subscribe-error" : undefined}
      use:focusOnMount
    />
    {#if found && fresh}
      <div class="found" role="status" data-subscribe-found>
        <span class="summary">{eventsText(found.events)} · {refreshText(found.refreshMinutes)} · {found.host}</span>
        {#if !changing}
          <label for="subscribe-name">Name</label>
          <input id="subscribe-name" type="text" maxlength="80" bind:value={name} disabled={busy} />
          <span class="label" id="subscribe-colour-label">Colour</span>
          <div class="swatches" role="radiogroup" aria-labelledby="subscribe-colour-label">
            {#each ACCOUNT_COLOURS as c (c)}
              <button
                type="button"
                role="radio"
                class="swatch"
                style="--c: var(--cal-{c});"
                aria-checked={colour === c}
                aria-label={COLOUR_NAMES[c - 1]}
                title={COLOUR_NAMES[c - 1]}
                disabled={busy}
                onclick={() => (colour = c)}
              ></button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
    {#if error}<p role="alert" class="error" id="subscribe-error">{error}</p>{/if}
    <div class="buttons">
      <button type="button" onclick={oncancel} disabled={busy}>Cancel</button>
      {#if fresh}
        <button type="submit" class="primary" disabled={busy || (!changing && name.trim() === "")}
          >{busy ? "Saving…" : changing ? "Change address" : "Save"}</button
        >
      {:else}
        <button type="submit" class="primary" disabled={busy || address.trim() === ""}>{busy ? "Reading…" : changing ? "Check" : "Subscribe"}</button>
      {/if}
    </div>
  </form>
{/snippet}

{#if dialog}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && !busy && oncancel()}>
    {@render body()}
  </div>
{:else}
  <!-- svelte-ignore a11y_no_static_element_interactions (Escape cancels, as the Cancel button) -->
  <div onkeydown={keys}>
    {@render body()}
  </div>
{/if}

<style>
  .subscribe {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .subscribe.dialog {
    width: min(30rem, 92vw);
  }
  h2,
  p {
    margin: 0;
  }
  /* The sheet's header already says it. */
  .sheet-title {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  h2 {
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  .hint,
  .summary {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  label,
  .label {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .found {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .swatches {
    display: flex;
    gap: var(--space-2);
  }
  .swatch {
    width: 24px;
    min-width: 24px;
    height: 24px;
    min-height: 24px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-full);
    background: var(--c);
    box-shadow: none;
  }
  .swatch:hover:not(:disabled) {
    background: var(--c);
    filter: brightness(1.08);
  }
  .swatch[aria-checked="true"] {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  .error {
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
</style>
