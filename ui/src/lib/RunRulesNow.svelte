<script lang="ts">
  import { onMount, untrack } from "svelte";
  import type { LocalRulesRun, Rules } from "../bridge";
  import { runCountLine } from "../settings/summary";
  import { runChoices, startFolder } from "./runRules";

  /**
   * Run rules now (card p5-14, D82; approved screen settings-rules-local-run):
   * the rules to run, the folder to run them in, optionally with its
   * subfolders, and how many stored messages they match, counted again on
   * each change. Run is off while nothing matches. `exec` counts (`run`
   * false) or queues the changes (`run` true); the dialog closes once the
   * changes are queued.
   */
  let {
    rules,
    exec,
    ondone,
    oncancel,
  }: {
    rules: Rules;
    exec: (blocks: number[], folder: string, subfolders: boolean, run: boolean) => Promise<LocalRulesRun>;
    ondone: (result: LocalRulesRun) => void;
    oncancel: () => void;
  } = $props();

  const choices = untrack(() => runChoices(rules));
  let chosen = $state<number[]>(choices.filter((c) => c.chosen).map((c) => c.block));
  let folder = $state(untrack(() => startFolder(rules)));
  let subfolders = $state(false);
  let counted = $state<LocalRulesRun | null>(null);
  let failure = $state<string | null>(null);
  let busy = $state(false);
  let box = $state<HTMLDivElement | null>(null);
  /** Answers to older counts are dropped. */
  let asked = 0;

  onMount(() => box?.querySelector<HTMLElement>("input:not([disabled]), select")?.focus());

  $effect(() => {
    const blocks = [...chosen];
    const where = folder;
    const sub = subfolders;
    const ask = ++asked;
    if (blocks.length === 0 || where === "") {
      counted = { total: 0, matched: 0, changed: 0, failed: 0 };
      return;
    }
    counted = null;
    exec(blocks, where, sub, false).then(
      (n) => {
        if (ask === asked) {
          counted = n;
          failure = null;
        }
      },
      (err: unknown) => {
        if (ask === asked) failure = err instanceof Error ? err.message : String(err);
      },
    );
  });

  function toggle(block: number, on: boolean) {
    chosen = on ? [...chosen, block] : chosen.filter((b) => b !== block);
  }

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }

  async function run() {
    if (busy || !counted || counted.matched === 0) return;
    busy = true;
    failure = null;
    try {
      // Top to bottom, as on new mail.
      const order = choices.map((c) => c.block).filter((b) => chosen.includes(b));
      ondone(await exec(order, folder, subfolders, true));
    } catch (err) {
      failure = err instanceof Error ? err.message : String(err);
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dialog dlg-m" bind:this={box} role="dialog" aria-modal="true" aria-labelledby="rrn-title" data-run-rules-now>
    <h2 id="rrn-title">Run rules now</h2>
    <p class="hint">Runs the rules you choose on mail already in a folder. Moves, flags and the rest are made on the server.</p>
    <div class="list" role="group" aria-label="Rules to run">
      {#each choices as c (c.block)}
        <label class="opt" class:dis={!c.runnable}>
          <input
            type="checkbox"
            checked={chosen.includes(c.block)}
            disabled={!c.runnable}
            onchange={(e) => toggle(c.block, e.currentTarget.checked)}
          />
          <span class="name">{c.name}</span>
          {#if c.note}<small>{c.note}</small>{/if}
        </label>
      {/each}
    </div>
    <div class="row2">
      <label for="rrn-folder">Run in</label>
      <select id="rrn-folder" bind:value={folder}>
        {#each rules.folders as f (f)}
          <option value={f}>{f}</option>
        {/each}
      </select>
    </div>
    <div class="row2">
      <span></span>
      <label class="opt"><input type="checkbox" bind:checked={subfolders} />Include subfolders</label>
    </div>
    <p class="count" aria-live="polite" data-run-count>
      {#if failure}<span role="alert" class="error">{failure}</span>
      {:else if counted}{runCountLine(counted.matched, counted.total, folder)}
      {:else}Counting…{/if}
    </p>
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="button" class="primary" disabled={busy || !counted || counted.matched === 0} onclick={() => void run()}>Run</button>
    </div>
  </div>
</div>

<style>
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  h2 {
    margin: 0;
  }
  .hint {
    margin: 0;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .list {
    display: grid;
    gap: 2px;
    margin-top: var(--space-1);
    padding: 6px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .opt {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
  }
  .opt small {
    margin-left: auto;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .opt.dis {
    color: var(--text-tertiary);
  }
  .row2 {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: var(--space-2);
  }
  .row2 > :first-child {
    width: 92px;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .row2 select {
    min-width: 200px;
  }
  .count {
    margin: var(--space-2) 0 0;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .error {
    color: var(--danger);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-2));
  }
</style>
