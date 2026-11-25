<script lang="ts">
  import type { ConditionKind, Rule, Rules } from "../bridge";

  let {
    current,
    onsave,
    oncancel,
    ondismiss,
  }: {
    current: Rules;
    onsave: (rules: Rule[], replaceForeign: boolean) => Promise<void>;
    oncancel: () => void;
    ondismiss: () => void;
  } = $props();

  const KINDS: { kind: ConditionKind; label: string }[] = [
    { kind: "from", label: "Sender contains" },
    { kind: "to", label: "To contains" },
    { kind: "cc", label: "Cc contains" },
    { kind: "subject", label: "Subject contains" },
    { kind: "attachment", label: "Has an attachment" },
  ];

  // The dialog edits a copy; it is created when the dialog opens.
  // svelte-ignore state_referenced_locally
  let rules = $state<Rule[]>(structuredClone($state.snapshot(current.rules)));
  // svelte-ignore state_referenced_locally
  let foreign = $state(current.foreign !== null);
  let replacing = $state(false);
  let editing = $state<number | null>(null);
  let draft = $state<Rule>(blank());
  let busy = $state(false);
  let error = $state<string | null>(null);

  function blank(): Rule {
    return {
      name: "",
      enabled: true,
      conditions: [{ kind: "subject", text: "" }],
      markRead: false,
      flag: false,
      action: "move",
      folder: current.folders[0] ?? "",
      stop: false,
    };
  }

  function describe(rule: Rule): string {
    const conditions = rule.conditions.length
      ? rule.conditions
          .map((c) =>
            c.kind === "attachment"
              ? "has an attachment"
              : `${KINDS.find((k) => k.kind === c.kind)?.label.toLowerCase()} “${c.text}”`,
          )
          .join(" and ")
      : "every message";
    const actions: string[] = [];
    if (rule.markRead) actions.push("mark as read");
    if (rule.flag) actions.push("flag");
    if (rule.action === "move") actions.push(`move to ${rule.folder}`);
    if (rule.action === "delete") actions.push("delete");
    if (rule.stop) actions.push("stop processing more rules");
    return `If ${conditions}: ${actions.join(", ")}`;
  }

  function add() {
    draft = blank();
    editing = rules.length;
  }

  function edit(index: number) {
    const rule = rules[index];
    if (!rule) return;
    draft = structuredClone($state.snapshot(rule));
    editing = index;
  }

  function move(index: number, by: number) {
    const target = index + by;
    if (target < 0 || target >= rules.length) return;
    const a = rules[index];
    const b = rules[target];
    if (!a || !b) return;
    rules[index] = b;
    rules[target] = a;
  }

  function remove(index: number) {
    rules.splice(index, 1);
  }

  function addCondition() {
    draft.conditions.push({ kind: "subject", text: "" });
  }

  function validateDraft(): string | null {
    if (!draft.name.trim()) return "Give the rule a name.";
    for (const c of draft.conditions) {
      if (c.kind !== "attachment" && !c.text.trim()) return "Fill in every condition or remove it.";
    }
    if (draft.action === "move" && !draft.folder) return "Choose the folder to move messages to.";
    if (!draft.markRead && !draft.flag && draft.action === "keep" && !draft.stop) {
      return "Choose at least one action.";
    }
    return null;
  }

  function keepDraft() {
    const problem = validateDraft();
    if (problem) {
      error = problem;
      return;
    }
    error = null;
    const rule = $state.snapshot(draft);
    rule.conditions = rule.conditions.map((c) => (c.kind === "attachment" ? { ...c, text: "" } : c));
    if (rule.action !== "move") rule.folder = "";
    if (editing !== null && editing < rules.length) rules[editing] = rule;
    else rules.push(rule);
    editing = null;
  }

  async function submit() {
    error = null;
    busy = true;
    try {
      await onsave($state.snapshot(rules), replacing);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      busy = false;
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      if (editing !== null) editing = null;
      else oncancel();
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="backdrop" role="dialog" aria-modal="true" aria-label="Rules">
  <div class="dialog">
    <h2>Rules</h2>
    <p class="hint">
      The server applies these rules to new mail, even when nomailer is closed. They run from top to
      bottom. A message that matches several rules gets the actions of each, unless a rule says to
      stop processing more rules.
    </p>
    {#if current.error}
      <p role="alert" class="error">
        The last change was not made: {current.error} The rules shown are the server's.
        <button type="button" class="link" onclick={ondismiss}>Dismiss</button>
      </p>
    {/if}
    {#if current.pending}
      <p class="hint">A change is waiting to be sent to the server.</p>
    {/if}

    {#if foreign && current.foreign && !replacing}
      <p class="warn">
        Another Sieve script, “{current.foreign.name}”, is active on this account. nomailer did not
        write it and cannot edit it. It is shown below, read-only.
      </p>
      <pre class="script">{current.foreign.text}</pre>
      <p class="hint">
        Replacing it deactivates that script (it is kept on the server) and makes your rules the
        active ones. Mail will no longer be handled by the script above. If you switched on
        Automatic replies, the server may have activated its own script for them; replacing it
        would stop the automatic reply, and your rules resume by themselves once it is switched
        off.
      </p>
      <div class="buttons">
        <button type="button" onclick={() => (replacing = true)}>Replace it with my rules…</button>
        <button type="button" onclick={oncancel}>Close</button>
      </div>
    {:else if editing !== null}
      <label>
        Rule name
        <input bind:value={draft.name} />
      </label>
      <fieldset>
        <legend>When a message arrives and</legend>
        {#each draft.conditions as condition, i (i)}
          <div class="row">
            <select bind:value={condition.kind} aria-label="Condition">
              {#each KINDS as k (k.kind)}
                <option value={k.kind}>{k.label}</option>
              {/each}
            </select>
            {#if condition.kind !== "attachment"}
              <input bind:value={condition.text} aria-label="Text" />
            {:else}
              <span class="grow"></span>
            {/if}
            <button type="button" onclick={() => draft.conditions.splice(i, 1)} aria-label="Remove condition">✕</button>
          </div>
        {/each}
        <button type="button" onclick={addCondition}>Add a condition</button>
        <p class="hint">All conditions must hold. With none, the rule applies to every message.</p>
      </fieldset>
      <fieldset>
        <legend>Do the following</legend>
        <label class="choice"><input type="checkbox" bind:checked={draft.markRead} /> Mark as read</label>
        <label class="choice"><input type="checkbox" bind:checked={draft.flag} /> Flag the message</label>
        <label class="choice">
          <input type="radio" name="action" value="keep" bind:group={draft.action} /> Leave it where it is
        </label>
        <label class="choice">
          <input type="radio" name="action" value="move" bind:group={draft.action} /> Move to folder
          <select bind:value={draft.folder} disabled={draft.action !== "move"} aria-label="Folder">
            {#each current.folders as folder (folder)}
              <option value={folder}>{folder}</option>
            {/each}
          </select>
        </label>
        <label class="choice">
          <input type="radio" name="action" value="delete" bind:group={draft.action} /> Delete (move to Trash)
        </label>
        <label class="choice"><input type="checkbox" bind:checked={draft.stop} /> Stop processing more rules</label>
      </fieldset>
      {#if error}
        <p role="alert" class="error">{error}</p>
      {/if}
      <div class="buttons">
        <button type="button" onclick={() => { editing = null; error = null; }}>Cancel</button>
        <button class="primary" type="button" onclick={keepDraft}>OK</button>
      </div>
    {:else}
      {#if replacing}
        <p class="warn">
          Saving will replace the active script “{current.foreign?.name}”. It stays on the server,
          inactive.
        </p>
      {/if}
      {#if rules.length === 0}
        <p class="hint">There are no rules yet.</p>
      {/if}
      <ol class="list">
        {#each rules as rule, i (i)}
          <li>
            <input
              type="checkbox"
              checked={rule.enabled}
              onchange={(e) => (rule.enabled = e.currentTarget.checked)}
              aria-label="Turn on {rule.name}"
            />
            <div class="grow">
              <strong>{rule.name}</strong>
              <div class="hint">{describe(rule)}</div>
            </div>
            <button type="button" onclick={() => move(i, -1)} disabled={i === 0} aria-label="Move up">↑</button>
            <button type="button" onclick={() => move(i, 1)} disabled={i === rules.length - 1} aria-label="Move down">↓</button>
            <button type="button" onclick={() => edit(i)}>Edit…</button>
            <button type="button" onclick={() => remove(i)}>Delete</button>
          </li>
        {/each}
      </ol>
      <div>
        <button type="button" onclick={add}>New rule…</button>
      </div>
      {#if error}
        <p role="alert" class="error">{error}</p>
      {/if}
      <div class="buttons">
        <button type="button" onclick={oncancel}>Cancel</button>
        <button class="primary" type="button" onclick={submit} disabled={busy}>{busy ? "Saving…" : "OK"}</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .dialog {    width: min(38rem, 94vw);
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  h2 {
    margin: 0;
  }
  fieldset {
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    padding: var(--space-3) var(--space-4);
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  label.choice {
    flex-direction: row;
    align-items: center;
    gap: var(--space-3);
  }
  .row {
    display: flex;
    gap: var(--space-3);
    align-items: center;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .list li {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    padding: var(--space-3) var(--space-3);
  }
  .script {
    margin: 0;
    padding: var(--space-3);
    max-height: 14rem;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    white-space: pre-wrap;
    word-break: break-word;
  }
  .row input:not([type]),
  .row input[aria-label="Text"] {
    flex: 1;
    min-width: 0;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .warn {
    font-size: var(--text-md);
    margin: 0;
    padding: var(--space-3) var(--space-4);
    background: var(--sun-soft);
    color: var(--sun-text);
    border: 1px solid var(--sun-line);
    border-radius: var(--radius-md);
  }
  .error {
    margin: 0;
    font-size: var(--text-md);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
</style>
