<script lang="ts">
  import { onMount } from "svelte";
  import type { Mailbox } from "../bridge";
  import { mailboxTree } from "./format";

  /**
   * "Upload to server…" on a folder on this computer (card ux-41, D51, slice
   * 5): the server folder that receives its messages, and whether a copy
   * stays on this computer. The upload runs as an import job; its progress
   * is in Settings, Import data files. Escape cancels.
   */
  let {
    folder,
    mailboxes,
    onupload,
    oncancel,
  }: {
    folder: Mailbox;
    mailboxes: Mailbox[];
    onupload: (target: number, keepCopy: boolean) => void;
    oncancel: () => void;
  } = $props();

  /** Server folders that can hold mail: not on this computer, not read only. */
  let targets = $derived(
    mailboxTree(mailboxes.filter((m) => !m.local && !m.readOnly)).filter(
      (n) => !n.mailbox.rights || n.mailbox.rights.includes("mayAddItems"),
    ),
  );
  let target = $state<number | null>(null);
  let keepCopy = $state(false);
  let select = $state<HTMLSelectElement | null>(null);
  let count = $derived(folder.total ?? 0);

  onMount(() => {
    target = targets.find((n) => n.mailbox.role === "inbox")?.mailbox.id ?? targets[0]?.mailbox.id ?? null;
    select?.focus();
  });

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="up-title" aria-describedby="up-text" data-upload-dialog>
  <form
    class="frame"
    onsubmit={(e) => {
      e.preventDefault();
      if (target !== null) onupload(target, keepCopy);
    }}
  >
    <h2 id="up-title">Upload to server</h2>
    <p id="up-text">
      {count === 1 ? "The message" : "The " + count.toLocaleString("en-US") + " messages"} in “{folder.name}” go to the server
      folder you choose, with their flags and dates. A message that folder already has is skipped.
    </p>
    <label for="up-target">Server folder</label>
    <select id="up-target" bind:this={select} bind:value={target}>
      {#each targets as n (n.mailbox.id)}
        <option value={n.mailbox.id}>{" ".repeat(n.depth)}{n.mailbox.name}</option>
      {/each}
    </select>
    <label class="choice"><input type="checkbox" bind:checked={keepCopy} />Keep a copy on this computer</label>
    {#if !keepCopy}<p class="muted">Each copy on this computer is deleted once the server has it.</p>{/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="submit" class="primary" disabled={target === null}>Upload</button>
    </div>
  </form>
  </div>
</div>

<style>
  .dialog {
    width: min(26rem, 92vw);
  }
  .frame {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2,
  p {
    margin: 0;
  }
  label {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text);
  }
  .muted {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
</style>
