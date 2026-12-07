<script lang="ts">
  /**
   * "Switch to plain text?" (card ux-97, D96; screen
   * `cmpx-plain-text-confirm`): what the message loses, with focus on
   * Cancel, because Undo does not bring the formatting back.
   */
  import { onMount } from "svelte";

  let {
    losses,
    mac,
    onswitch,
    oncancel,
  }: {
    /** The lines of the list, from `lossLines`; empty when nothing is lost. */
    losses: string[];
    /** True on macOS: the Undo shortcut is shown as Cmd+Z. */
    mac: boolean;
    onswitch: () => void;
    oncancel: () => void;
  } = $props();

  let cancelButton: HTMLButtonElement | undefined = $state();
  onMount(() => cancelButton?.focus());
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="backdrop"
  role="alertdialog"
  aria-modal="true"
  aria-labelledby="nm-plain-title"
  aria-describedby="nm-plain-body"
  tabindex="-1"
  onkeydown={(e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }}
>
  <div class="dialog dlg-s plain">
    <h2 id="nm-plain-title">Switch to plain text?</h2>
    <div id="nm-plain-body">
      {#if losses.length > 0}
        <p>This message will lose its formatting:</p>
        <ul>
          {#each losses as line (line)}
            <li>{line}</li>
          {/each}
        </ul>
      {:else}
        <p>The message is sent as plain text, without formatting.</p>
      {/if}
      <p class="note">Your signature is sent as plain text too. Undo ({mac ? "⌘Z" : "Ctrl+Z"}) does not bring the formatting back.</p>
    </div>
    <div class="buttons">
      <button bind:this={cancelButton} type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="button" onclick={onswitch}>Switch to plain text</button>
    </div>
  </div>
</div>

<style>
  .plain {
    width: 440px;
  }
  p {
    margin: var(--space-3) 0 0;
    color: var(--text-secondary);
  }
  ul {
    margin: var(--space-3) 0 0;
    padding-left: 1.3em;
    display: grid;
    gap: 4px;
  }
  .note {
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
  }
</style>
