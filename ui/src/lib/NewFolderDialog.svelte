<script lang="ts">
  import { onMount, untrack } from "svelte";
  import type { Mailbox } from "../bridge";
  import HelpTip from "./HelpTip.svelte";
  import Icon from "./Icon.svelte";
  import { LOCAL_FOLDER_HELP, newFolderPlaces, newFolderProblem } from "./popFolders";

  /**
   * New folder (card p6-03, D74; approved screen mail-pop-new-folder; on
   * every account that can create folders, card ux-74): a name, where to put
   * it (the place the command was opened from by default), and, for an
   * account whose folders are on this computer, the line "On this computer
   * only" with its [?]. Create is off while the name is
   * empty; a sibling with the same name is shown under the field. Enter
   * creates, Escape cancels. The folder is created through the queue by
   * `oncreate`, which resolves with the new folder or rejects with the
   * reason, shown here.
   */
  let {
    accountName,
    mailboxes,
    parentId = null,
    local = true,
    oncreate,
    oncancel,
  }: {
    accountName: string;
    mailboxes: Mailbox[];
    parentId?: number | null;
    /** The account's folders are on this computer: shows "On this computer only". */
    local?: boolean;
    oncreate: (name: string, parentId: number | null) => Promise<void>;
    oncancel: () => void;
  } = $props();

  let name = $state("");
  // svelte-ignore state_referenced_locally
  let place = $state<number | null>(untrack(() => parentId));
  let busy = $state(false);
  let failure = $state<string | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  let places = $derived(newFolderPlaces(accountName, mailboxes));
  /** A duplicate shows at once; an empty name only turns Create off. */
  let problem = $derived(name.trim() === "" ? null : newFolderProblem(name, place, mailboxes));

  onMount(() => input?.focus());

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy || name.trim() === "" || problem) return;
    busy = true;
    failure = null;
    try {
      await oncreate(name.trim(), place);
    } catch (err) {
      failure = err instanceof Error ? err.message : String(err);
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="nf-title" data-new-folder>
    <form class="frame" onsubmit={submit}>
      <h2 id="nf-title">New folder</h2>
      <div class="field">
        <label for="nf-name">Name</label>
        <input
          id="nf-name"
          bind:this={input}
          bind:value={name}
          type="text"
          maxlength="255"
          autocomplete="off"
          spellcheck="false"
          aria-invalid={problem !== null}
          aria-describedby={problem || failure ? "nf-error" : undefined}
        />
        {#if problem || failure}<p id="nf-error" role="alert" class="error">{problem ?? failure}</p>{/if}
      </div>
      <div class="field">
        <label for="nf-place">Put it in</label>
        <select id="nf-place" bind:value={place}>
          {#each places as p (p.id ?? "top")}
            <option value={p.id}>{"  ".repeat(Math.max(0, p.depth - 1))}{p.label}</option>
          {/each}
        </select>
      </div>
      {#if local}
        <div class="loc" data-local-line>
          <Icon name="info" size={14} /><span>On this computer only</span>
          <HelpTip label="About folders on this computer" text={LOCAL_FOLDER_HELP} />
        </div>
      {/if}
      <div class="buttons">
        <button type="button" onclick={oncancel}>Cancel</button>
        <button type="submit" class="primary" disabled={busy || name.trim() === "" || problem !== null}>Create</button>
      </div>
    </form>
  </div>
</div>

<style>
  .dialog {
    width: min(25rem, 92vw);
  }
  .frame {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2 {
    margin: 0;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  label {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .loc {
    display: flex;
    align-items: center;
    gap: 6px;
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
