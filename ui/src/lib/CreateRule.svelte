<script lang="ts">
  import { onMount } from "svelte";
  import { ARRIVAL_CREATE_NOTE, LOCAL_LINE } from "../settings/summary";
  import type { Address, CoreBridge, RuleEdit, Rules } from "../bridge";
  import { formProblem, matchWording, ruleFromForm, suggestRule, type RuleForm } from "./createRule";

  /**
   * Create rule from the selected message (card p2-23; Outlook's Create
   * Rule): conditions suggested from its sender, recipient and subject,
   * actions as in Settings → Rules, and "Also run this rule now" on the
   * messages already in the folder, with the number that match shown first.
   * The rule is saved like any other (a Sieve script on the server, through
   * the operation queue); running it queues moves and flags like changes made
   * by hand.
   */
  let {
    bridge,
    accountId,
    rules,
    message,
    mailboxId,
    folderName,
    folderPath,
    onclose,
    onallrules,
  }: {
    bridge: CoreBridge;
    accountId: number;
    /** The account's rules as the store holds them (folders to move to, a foreign script). */
    rules: Rules;
    message: { from: Address[]; to: Address[]; subject: string | null };
    /** The folder the message is shown in; "run now" works on it. */
    mailboxId: number | null;
    folderName: string | null;
    /** Its rule path, so the default target is another folder. */
    folderPath: string | null;
    /** `text` is what to tell the user; null when nothing was saved. */
    onclose: (text: string | null) => void;
    onallrules: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let form = $state<RuleForm>(suggestRule(message, rules.folders, folderPath));
  let runNow = $state(false);
  let count = $state<number | null>(null);
  let countError = $state<string | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let nameBox = $state<HTMLInputElement | null>(null);

  const problem = $derived(formProblem(form));

  onMount(() => {
    nameBox?.focus();
    nameBox?.select();
  });

  // The count follows the form; it reads the store only.
  let counting = 0;
  $effect(() => {
    const ticket = ++counting;
    if (mailboxId === null || problem !== null) {
      count = null;
      countError = null;
      return;
    }
    const rule = ruleFromForm($state.snapshot(form));
    const wait = setTimeout(() => {
      bridge
        .countRuleMatches(mailboxId, rule)
        .then((r) => {
          if (ticket !== counting) return;
          count = r.matched;
          countError = null;
        })
        .catch((e: unknown) => {
          if (ticket !== counting) return;
          count = null;
          countError = e instanceof Error ? e.message : String(e);
        });
    }, 150);
    return () => clearTimeout(wait);
  });

  /** Why a rule cannot be added here, if it cannot. */
  function blockedReason(r: Rules): string | null {
    if (r.reserved) {
      return `The server's script for automatic replies, “${r.reserved.name}”, is active on this account. Open All rules to replace it first.`;
    }
    if (r.unreadable) return "NoMailer cannot read the rules script on the server. Change the rules in webmail.";
    return null;
  }

  async function submit() {
    if (busy) return;
    if (problem) {
      error = problem;
      return;
    }
    const blocked = blockedReason(rules);
    if (blocked) {
      error = blocked;
      return;
    }
    busy = true;
    error = null;
    const rule = ruleFromForm($state.snapshot(form));
    try {
      // Read the rules again: they may have changed since the page loaded.
      // The rule goes after the others; the server's script keeps the rest
      // as it is (D72). If webmail changed the rules in between, try once
      // more on what the server holds now.
      let saved = false;
      for (let attempt = 0; attempt < 2 && !saved; attempt++) {
        const current = await bridge.getRules(accountId);
        const why = blockedReason(current);
        if (why) {
          error = why;
          busy = false;
          return;
        }
        const rows: RuleEdit[] = [
          ...current.rows.map((r) => ({ block: r.block, enabled: r.enabled, rule: null })),
          { block: null, enabled: true, rule },
        ];
        const answer = await bridge.setRules(accountId, current.base, current.expected, rows, false);
        saved = answer.conflict === null;
      }
      if (!saved) {
        error = "The rules changed in webmail while saving. Try again.";
        busy = false;
        return;
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      busy = false;
      return;
    }
    let text = `Rule “${rule.name}” saved.`;
    if (runNow && mailboxId !== null && count !== null && count > 0) {
      try {
        const run = await bridge.runRuleNow(mailboxId, rule);
        text += ` Ran it on ${run.changed} message${run.changed === 1 ? "" : "s"} in ${folderName ?? "the folder"}${
          run.failed > 0 ? `; ${run.failed} could not be changed` : ""
        }.`;
      } catch (e) {
        text += ` It could not be run on existing messages: ${e instanceof Error ? e.message : String(e)}`;
      }
    }
    onclose(text);
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose(null);
    } else if (e.key === "Enter" && !(e.target instanceof HTMLButtonElement) && !(e.target instanceof HTMLSelectElement)) {
      e.preventDefault();
      void submit();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keydown} onmousedown={(e) => e.target === e.currentTarget && onclose(null)}>
  <div class="dialog dlg-m" role="dialog" aria-modal="true" aria-labelledby="create-rule-title">
    <h2 id="create-rule-title">Create rule</h2>
    <p class="muted based">
      Based on “{message.subject?.trim() || "(no subject)"}”{#if message.from[0]}{" from "}{message.from[0].name || message.from[0].email}{/if}.
    </p>

    <div class="grid">
      <label for="rule-name">Rule name</label>
      <input id="rule-name" bind:this={nameBox} bind:value={form.name} />
    </div>

    <h3>When a new message arrives and all of these are true</h3>
    <div class="grid">
      <label class="check"><input type="checkbox" bind:checked={form.from.on} /> From</label>
      <input aria-label="From contains" bind:value={form.from.text} disabled={!form.from.on} />
      <label class="check"><input type="checkbox" bind:checked={form.to.on} /> To</label>
      <input aria-label="To contains" bind:value={form.to.text} disabled={!form.to.on} />
      <label class="check"><input type="checkbox" bind:checked={form.subject.on} /> Subject contains</label>
      <input aria-label="Subject contains" bind:value={form.subject.text} disabled={!form.subject.on} />
      <label class="check"><input type="checkbox" bind:checked={form.attachment} /> Has an attachment</label>
      <input aria-label="Any attachment" value="Any attachment" disabled />
    </div>

    <h3>Do the following</h3>
    <div class="grid">
      <label class="check"><input type="checkbox" bind:checked={form.move.on} /> Move to folder</label>
      <select aria-label="Folder" bind:value={form.move.folder} disabled={!form.move.on}>
        {#each rules.folders as folder (folder)}
          <option value={folder}>{folder}</option>
        {/each}
      </select>
    </div>
    <label class="check solo"><input type="checkbox" bind:checked={form.markRead} /> Mark as read</label>
    <label class="check solo"><input type="checkbox" bind:checked={form.flag} /> Flag the message</label>
    <label class="check solo"><input type="checkbox" bind:checked={form.stop} /> Stop processing more rules</label>

    {#if mailboxId !== null}
      <hr />
      <label class="check solo">
        <input type="checkbox" bind:checked={runNow} disabled={countError !== null || count === 0} />
        <span>
          Also run this rule now on messages already in {folderName ?? "this folder"}
          {#if count !== null}<span class="count">({matchWording(count)})</span>{/if}
        </span>
      </label>
      {#if countError}<p class="muted small">{countError}</p>{/if}
    {/if}

    <p class="info" role="note">
      {#if rules.arrival}
        <!-- An IMAP account whose server keeps no rules (card p5-14, D82). -->
        {ARRIVAL_CREATE_NOTE}
      {:else if rules.local}
        <!-- A POP account's rules run here as mail is downloaded (card p6-02, D73). -->
        {LOCAL_LINE}.
      {:else}
        Rules are saved on the server, so they run for every device, even when NoMailer is closed.
      {/if}
    </p>
    {#if error}<p role="alert" class="error">{error}</p>{/if}

    <div class="buttons">
      <button type="button" class="quiet" onclick={onallrules}>All rules…</button>
      <span class="grow"></span>
      <button type="button" onclick={() => onclose(null)}>Cancel</button>
      <button type="button" class="primary" onclick={() => void submit()} disabled={busy}>{busy ? "Saving…" : "OK"}</button>
    </div>
  </div>
</div>

<style>
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .dialog :global(h2) {
    margin: 0;
  }
  h3 {
    margin: var(--space-3) 0 0;
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
  }
  .based {
    margin: 0;
    font-size: var(--text-sm);
  }
  .muted {
    color: var(--text-tertiary);
  }
  .small {
    margin: 0;
    font-size: var(--text-sm);
  }
  .grid {
    display: grid;
    grid-template-columns: 11rem 1fr;
    gap: var(--space-2) var(--space-3);
    align-items: center;
    font-size: var(--text-md);
  }
  .grid input:not([type="checkbox"]),
  .grid select {
    width: 100%;
    min-width: 0;
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    font-size: var(--text-md);
  }
  .check.solo {
    padding-left: 0;
  }
  .count {
    color: var(--text-tertiary);
  }
  hr {
    width: 100%;
    margin: var(--space-2) 0;
    border: 0;
    border-top: 1px solid var(--line);
  }
  .info {
    margin: 0;
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-md);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-sm);
  }
  .error {
    margin: 0;
    font-size: var(--text-md);
  }
  .buttons {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
  .grow {
    flex: 1;
  }
</style>
