<script lang="ts">
  /**
   * Insert link or Edit link (card ux-94, D93; screen `cmp-link-dialog`):
   * Display as and Web address (URL). The composer inserts the link.
   */
  import { onMount } from "svelte";
  import { linkAddress } from "./linkDialog.ts";

  let {
    text,
    href,
    editing,
    onsave,
    onremove,
    oncancel,
  }: {
    /** The selected text, or the link's text when editing. */
    text: string;
    /** The link's address when editing, else "". */
    href: string;
    editing: boolean;
    onsave: (text: string, href: string) => void;
    onremove: () => void;
    oncancel: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let display = $state(text);
  // svelte-ignore state_referenced_locally
  let address = $state(href);
  let invalid = $state(false);
  let displayField: HTMLInputElement | undefined = $state();
  let addressField: HTMLInputElement | undefined = $state();

  onMount(() => {
    if (display === "") displayField?.focus();
    else addressField?.focus();
  });

  function submit(event: Event) {
    event.preventDefault();
    const checked = linkAddress(address);
    if (checked === null) {
      invalid = true;
      addressField?.focus();
      return;
    }
    onsave(display, checked);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={editing ? "Edit link" : "Insert link"}
  tabindex="-1"
  onkeydown={(e) => {
    // Inside the composer, so this runs before the composer's own Escape (close).
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }}
>
  <form class="dialog dlg-s" onsubmit={submit}>
    <h2>{editing ? "Edit link" : "Insert link"}</h2>
    <label>
      Display as
      <input bind:this={displayField} bind:value={display} />
    </label>
    <label>
      Web address (URL)
      <input
        bind:this={addressField}
        bind:value={address}
        class:invalid
        aria-invalid={invalid}
        aria-describedby={invalid ? "link-problem" : undefined}
        placeholder="https://"
        oninput={() => (invalid = false)}
      />
    </label>
    {#if invalid}
      <p id="link-problem" role="alert" class="error">Enter a web address that starts with https://</p>
    {:else}
      <p class="hint">If Display as is empty, the address is shown.</p>
    {/if}
    <div class="buttons">
      <button type="button" class="quiet remove" disabled={!editing} onclick={onremove}>Remove link</button>
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit">OK</button>
    </div>
  </form>
</div>

<style>
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-bottom: var(--space-4);
  }
  input.invalid {
    border-color: var(--danger);
  }
  .hint,
  .error {
    margin: 0;
    font-size: var(--text-sm);
  }
  .hint {
    color: var(--text-secondary);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
  }
  .remove {
    margin-right: auto;
  }
</style>
