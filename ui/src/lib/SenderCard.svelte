<script lang="ts">
  import { onMount } from "svelte";
  import type { Address, Contact, CoreBridge } from "../bridge";
  import Icon from "./Icon.svelte";
  import { addressFull, initials, senderTint } from "./format";

  /**
   * The contact card of a message's sender (D28 mockups): the contact when
   * the address is in one of the account's address books, otherwise an offer
   * to add it. Nothing is added without the user choosing it, and a vCard
   * attached to a message is never read here (invariant 7). The lookup reads
   * the local store only.
   */
  let {
    bridge,
    accountId,
    sender,
    oncompose,
    oncontact,
    onaddcontact,
    onclose,
  }: {
    bridge: CoreBridge;
    accountId: number;
    sender: Address;
    oncompose: (to: string) => void;
    oncontact: (contactId: number) => void;
    onaddcontact: (name: string | null, email: string) => void;
    onclose: () => void;
  } = $props();

  let contact = $state<Contact | null>(null);
  let checked = $state(false);
  let copied = $state(false);
  let card: HTMLDivElement | undefined = $state();

  onMount(() => {
    bridge
      .findContact(accountId, sender.email)
      .then((c) => (contact = c))
      .catch(() => {})
      .finally(() => (checked = true));
    card?.querySelector<HTMLElement>("button")?.focus();
  });

  function outside(e: PointerEvent) {
    if (card && e.target instanceof Node && !card.contains(e.target)) onclose();
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(sender.email);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {
      // The clipboard may be unavailable; the address stays selectable.
    }
  }

  const name = $derived(contact?.displayName || sender.name || sender.email);
  const work = $derived(contact ? [contact.title, contact.organization].filter((s) => s !== "").join(" · ") : "");
  const phone = $derived(contact?.phones[0]?.value ?? null);
</script>

<svelte:window onpointerdown={outside} onkeydown={keydown} />

<div class="card" role="dialog" aria-label="Contact card for {name}" bind:this={card}>
  <div class="head">
    <span class="avatar tint-{senderTint(sender)}" aria-hidden="true">{initials({ name, email: sender.email })}</span>
    <div class="who">
      <strong>{name}</strong>
      {#if work}<span class="muted">{work}</span>{:else if name !== sender.email}<span class="muted">{sender.email}</span>{/if}
    </div>
  </div>
  <div class="lines">
    <div class="line">
      <Icon name="mail" /><span class="value">{sender.email}</span>
      <button class="quiet copy" aria-label="Copy address" onclick={() => void copy()}>{copied ? "Copied" : "Copy"}</button>
    </div>
    {#if phone}<div class="line"><Icon name="read" /><span class="value">{phone}</span></div>{/if}
  </div>
  {#if checked && !contact}
    <div class="not-known" role="status">
      <Icon name="info" /><span>Not in your contacts</span>
      <button class="link" onclick={() => { onclose(); onaddcontact(sender.name, sender.email); }}>Add…</button>
    </div>
  {/if}
  <div class="actions">
    <button onclick={() => { onclose(); oncompose(addressFull(sender)); }}><Icon name="mail" /> Email</button>
    {#if contact}
      <button class="link open" onclick={() => { onclose(); oncontact(contact!.id); }}>Open contact</button>
    {/if}
  </div>
</div>

<style>
  .card {
    position: absolute;
    top: calc(100% + var(--space-2));
    left: 0;
    z-index: 15;
    box-sizing: border-box;
    width: min(22rem, 90vw);
    display: grid;
    gap: var(--space-4);
    padding: var(--space-5);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    font-size: var(--text-md);
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-4);
  }
  .avatar {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 44px;
    height: 44px;
    border-radius: var(--radius-full);
    font-weight: var(--weight-strong);
  }
  .tint-1 {
    background: var(--cal-1-soft);
    color: var(--cal-1-text);
  }
  .tint-2 {
    background: var(--cal-2-soft);
    color: var(--cal-2-text);
  }
  .tint-3 {
    background: var(--cal-3-soft);
    color: var(--cal-3-text);
  }
  .tint-4 {
    background: var(--cal-4-soft);
    color: var(--cal-4-text);
  }
  .who {
    display: grid;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .who strong {
    font-size: var(--text-base);
  }
  .lines {
    display: grid;
    gap: var(--space-3);
  }
  .line {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--text-secondary);
  }
  .value {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--text);
  }
  .copy {
    min-height: 0;
    font-size: var(--text-xs);
  }
  .not-known {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-md);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .not-known span {
    flex: 1;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding-top: var(--space-3);
    border-top: 1px solid var(--line);
  }
  .actions button:not(.link) {
    display: inline-flex;
    align-items: center;
    gap: var(--space-3);
  }
  .open {
    margin-left: auto;
  }
</style>
