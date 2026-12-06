<script lang="ts">
  /**
   * The Signature menu of the composer (card ux-96, screen
   * `cmp-signature-menu`): the signatures that exist, grouped under the
   * sending address and "Other addresses", then No signature and
   * Signatures…. It only chooses; the composer replaces the signature in the
   * body. Opens under a button inside a `position: relative` wrapper (the
   * toolbar's `menu-wrap`): `<SignatureMenu model current onpick onmanage onclose />`.
   * Arrow keys move, Enter chooses, Escape closes.
   */
  import { onMount, tick } from "svelte";
  import Icon from "./Icon.svelte";
  import type { SignatureChoice, SignatureMenuModel } from "./composerExtras";

  let {
    model,
    current,
    onpick,
    onmanage,
    onclose,
  }: {
    model: SignatureMenuModel;
    /** The key of the choice that is in the message now. */
    current: string;
    onpick: (choice: SignatureChoice) => void;
    /** Signatures…: Settings, Signatures. */
    onmanage: () => void;
    onclose: () => void;
  } = $props();

  let menu = $state<HTMLDivElement | null>(null);

  const buttons = () => (menu ? [...menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")] : []);

  onMount(() => {
    void tick().then(() => (buttons().find((b) => b.dataset.key === current) ?? buttons()[0])?.focus());
  });

  function keydown(e: KeyboardEvent) {
    const list = buttons();
    const at = list.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      list[(at + 1) % list.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      list[(at - 1 + list.length) % list.length]?.focus();
    } else if (e.key === "Tab") {
      onclose();
    }
  }
</script>

<svelte:window onmousedown={(e) => {
  if (!(e.target instanceof Element) || !e.target.closest(".signature-menu")) onclose();
}} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="signature-menu" bind:this={menu} role="menu" tabindex="-1" aria-label="Signature" data-testid="signature-menu" onkeydown={keydown}>
  {#snippet item(choice: SignatureChoice)}
    <button
      type="button"
      role="menuitemradio"
      aria-checked={current === choice.key}
      data-key={choice.key}
      disabled={choice.disabled}
      onclick={() => onpick(choice)}
    >
      <span class="ck">{#if current === choice.key}<Icon name="check" size={14} />{/if}</span>{choice.label}
    </button>
  {/snippet}
  {#if model.own.length > 0}
    <div role="group" aria-label={model.address}>
      <p class="head" aria-hidden="true">{model.address}</p>
      {#each model.own as choice (choice.key)}{@render item(choice)}{/each}
    </div>
  {/if}
  {#if model.others.length > 0}
    <div role="group" aria-label="Other addresses">
      <p class="head" aria-hidden="true">Other addresses</p>
      {#each model.others as choice (choice.key)}{@render item(choice)}{/each}
    </div>
  {/if}
  <hr />
  {@render item(model.none)}
  <button type="button" role="menuitem" onclick={onmanage}><span class="ck"></span>Signatures…</button>
</div>

<style>
  .signature-menu {
    position: absolute;
    top: 100%;
    right: 0;
    z-index: 6;
    margin-top: var(--space-1);
    min-width: 15rem;
    max-width: 90vw;
    padding: var(--space-1);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    text-align: left;
  }
  .head {
    margin: 0;
    padding: var(--space-2) var(--space-3) var(--space-1);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-secondary);
  }
  hr {
    margin: var(--space-1) var(--space-2);
    border: 0;
    border-top: 1px solid var(--line);
  }
  button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    justify-content: flex-start;
    padding: var(--space-2) var(--space-3);
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    white-space: nowrap;
    text-align: left;
  }
  button:focus {
    outline: none;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--accent);
    color: var(--accent-text);
  }
  button:disabled {
    color: var(--text-disabled);
  }
  .ck {
    display: inline-grid;
    place-items: center;
    width: 14px;
    flex: none;
  }
</style>
