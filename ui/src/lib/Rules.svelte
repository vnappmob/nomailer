<script lang="ts">
  /**
   * The Rules dialog (cards p2-03 and p5-09, D72; approved screens
   * settings-rules-webmail, settings-rule-edit-webmail and
   * settings-rules-changed). It edits the server's active Sieve script rule
   * by rule: rules the editor can represent are edited here, others are
   * kept as they are ("Created in webmail") and can only be moved, switched
   * when the core says so, or deleted after a confirmation. Saving sends the
   * text the list was made on; when webmail changed the rules meanwhile,
   * nothing is saved and the dialog offers to apply the changes again.
   * A read-only rule opens in View rule (card ux-68, approved screen
   * settings-rule-view-webmail): the same form, locked, with the parts the
   * editor cannot show as their Sieve text and "Duplicate as new rule".
   */
  import type { ConditionKind, Rule, RuleEdit, RuleParts, RuleRow, Rules, RulesConflict } from "../bridge";
  import { copyName, notCopiedText, roStrip } from "./ruleView";
  import { ARRIVAL_DIALOG_LINE, ARRIVAL_HELP, LOCAL_HELP, LOCAL_LINE, ruleSummary } from "../settings/summary";
  import { CHOOSE_FOLDER, folderNotFound, rulePicker } from "./popFolders";
  import HelpTip from "./HelpTip.svelte";
  import Icon from "./Icon.svelte";

  let {
    current,
    onsave,
    oncancel,
    ondismiss,
    onreload,
    onnewfolder,
  }: {
    current: Rules;
    /** Saves; resolves with the conflict when webmail changed the rules, else null. */
    onsave: (base: string, expected: string | null, rows: RuleEdit[], replaceReserved: boolean) => Promise<RulesConflict | null>;
    oncancel: () => void;
    /** Drops a refused save ("Keep the webmail version"). */
    ondismiss: () => Promise<void> | void;
    /** Reads the rules again; resolves with what the store holds now. */
    onreload: () => Promise<Rules | null>;
    /**
     * "New folder…" in the folder list of local rules (card p6-03): opens
     * the New folder dialog and resolves with the new folder's path once
     * `current` lists it, or null when cancelled.
     */
    onnewfolder?: () => Promise<string | null>;
  } = $props();

  /** The option value of "New folder…" in the folder list. */
  const NEW_FOLDER = "\u0000new";

  const KINDS: { kind: ConditionKind; label: string }[] = [
    { kind: "from", label: "Sender contains" },
    { kind: "to", label: "To contains" },
    { kind: "cc", label: "Cc contains" },
    { kind: "subject", label: "Subject contains" },
    { kind: "attachment", label: "Has an attachment" },
  ];

  const SYNC_HELP =
    "The server runs these rules on new mail from top to bottom, even when NoMailer is closed. Changes made here or in webmail show up in both. Rules NoMailer cannot edit are marked “Created in webmail” and kept as they are.";
  const KEEP_HELP = "NoMailer keeps this rule as it is: you can move, turn off or delete it here, and edit it in webmail.";
  const EDIT_HELP =
    "Saving here changes it in webmail too. It only uses conditions and actions NoMailer can edit, so it works the same in both.";

  /** A row of the dialog's own copy of the list. */
  interface Item {
    key: number;
    /** The block of `base` it is; null for a new rule. */
    block: number | null;
    name: string;
    enabled: boolean;
    rule: Rule | null;
    /** The editor changed the rule. */
    edited: boolean;
    summary: string;
    reason: string | null;
    canToggle: boolean;
    webmail: boolean;
    changed: boolean;
    /** A read-only rule's parts for View rule (card ux-68). */
    parts: RuleParts | null;
  }

  let nextKey = 0;
  function items(rows: RuleRow[]): Item[] {
    return rows.map((r) => ({
      key: nextKey++,
      block: r.block,
      name: r.name,
      enabled: r.enabled,
      rule: r.rule ? ($state.snapshot(r.rule) as Rule) : null,
      edited: false,
      summary: r.summary,
      reason: r.reason,
      canToggle: r.canToggle,
      webmail: r.webmail,
      changed: r.changed,
      parts: r.parts ?? null,
    }));
  }

  // The dialog edits a copy; it is created when the dialog opens.
  // svelte-ignore state_referenced_locally
  let shown = $state<Rules>(current);
  // svelte-ignore state_referenced_locally
  let list = $state<Item[]>(changedMarked(current.rows, current.conflict));
  // svelte-ignore state_referenced_locally
  let base = $state(current.base);
  // svelte-ignore state_referenced_locally
  let expected = $state<string | null>(current.expected);
  // svelte-ignore state_referenced_locally
  let conflict = $state<RulesConflict | null>(current.conflict);
  /** The conflict came from a save the queue refused, which "Keep the webmail version" drops. */
  // svelte-ignore state_referenced_locally
  let refused = $state(current.conflict !== null);
  let replacing = $state(false);
  let editing = $state<number | null>(null);
  let draft = $state<Rule>(blank());
  let draftWebmail = $state(false);
  /** The read-only rule open in View rule. */
  let viewing = $state<number | null>(null);
  /** "Not copied: …" above a rule made by Duplicate as new rule. */
  let copyNote = $state<string | null>(null);
  let confirming = $state<number | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  /** The server's rows, with the ones webmail changed marked from the conflict. */
  function changedMarked(rows: RuleRow[], c: RulesConflict | null): Item[] {
    const names = new Set((c?.rows ?? []).filter((r) => r.changed).map((r) => r.name));
    return items(rows.map((r) => ({ ...r, changed: names.has(r.name) })));
  }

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

  function summaryOf(item: Item): string {
    return item.rule ? ruleSummary(item.rule, current.local, current.folders, current.arrival) : item.summary;
  }

  /** The folder list: grouped with "New folder…" for local rules (card p6-03), else as the server names them. */
  let picker = $derived(
    current.local && onnewfolder
      ? rulePicker(current.folders, current.folderRoles, current.folderSeparator ?? "/")
      : current.folders.map((f) => ({ kind: "folder" as const, value: f, label: f, depth: 0 })),
  );
  /** The rule being edited names a folder the account no longer has. */
  let draftMissing = $derived(current.local && draft.action === "move" && draft.folder === "");
  let pickingFolder = $state(false);

  async function folderChosen(e: Event & { currentTarget: HTMLSelectElement }) {
    const value = e.currentTarget.value;
    if (value !== NEW_FOLDER) {
      draft.folder = value;
      return;
    }
    // The list shows the old choice while the dialog is open.
    e.currentTarget.value = draft.folder;
    if (!onnewfolder || pickingFolder) return;
    pickingFolder = true;
    try {
      const made = await onnewfolder();
      if (made !== null) draft.folder = made;
    } finally {
      pickingFolder = false;
    }
  }

  function add() {
    draft = blank();
    draftWebmail = false;
    copyNote = null;
    editing = -1;
    error = null;
  }

  function edit(index: number) {
    const item = list[index];
    if (!item?.rule) return;
    draft = structuredClone($state.snapshot(item.rule));
    // A local rule whose folder is gone: the list asks for another (card p6-03).
    if (folderNotFound(draft, current)) draft.folder = "";
    draftWebmail = item.webmail;
    copyNote = null;
    editing = index;
    error = null;
  }

  function view(index: number) {
    const item = list[index];
    if (!item || item.rule) return;
    viewing = index;
  }

  /** "Duplicate as new rule": New rule with the parts the editor can show; the original stays as it is. */
  function duplicate(item: Item) {
    const p = item.parts;
    if (!p?.copyable) return;
    const copy = structuredClone($state.snapshot(p.rule)) as Rule;
    draft = { ...copy, name: copyName(item.name), enabled: true };
    draftWebmail = false;
    copyNote = notCopiedText(p.notCopied);
    viewing = null;
    editing = -1;
    error = null;
  }

  function move(index: number, by: number) {
    const target = index + by;
    const a = list[index];
    const b = list[target];
    if (!a || !b) return;
    list[index] = b;
    list[target] = a;
  }

  function remove(index: number) {
    const item = list[index];
    if (!item) return;
    if (item.rule === null) {
      // Webmail loses it too: ask first.
      confirming = index;
      return;
    }
    list.splice(index, 1);
  }

  function confirmRemove() {
    if (confirming !== null) list.splice(confirming, 1);
    confirming = null;
  }

  function validateDraft(): string | null {
    if (!draft.name.trim()) return "Give the rule a name.";
    for (const c of draft.conditions) {
      if (c.kind !== "attachment" && !c.text.trim()) return "Fill in every condition or remove it.";
    }
    if (draft.action === "move" && !draft.folder) return current.local ? CHOOSE_FOLDER : "Choose the folder to move messages to.";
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
    if (rule.action === "keep") rule.folder = "";
    const at = editing;
    if (at !== null && at >= 0 && list[at]) {
      const item = list[at];
      item.rule = rule;
      item.name = rule.name;
      item.enabled = rule.enabled;
      item.edited = true;
    } else {
      list.push({
        key: nextKey++,
        block: null,
        name: rule.name,
        enabled: true,
        rule,
        edited: true,
        summary: "",
        reason: null,
        canToggle: true,
        webmail: false,
        changed: false,
        parts: null,
      });
    }
    editing = null;
  }

  function toggle(item: Item, on: boolean) {
    item.enabled = on;
    if (item.rule) item.rule.enabled = on;
  }

  function rowsToSave(): RuleEdit[] {
    return list.map((item) =>
      item.rule && (item.edited || item.block === null)
        ? { block: item.block, enabled: item.enabled, rule: { ...$state.snapshot(item.rule), enabled: item.enabled } }
        : { block: item.block, enabled: item.enabled, rule: null },
    );
  }

  async function submit() {
    error = null;
    busy = true;
    try {
      const answer = await onsave(base, expected, rowsToSave(), replacing);
      if (answer) {
        // Webmail changed the rules since this list was read: show its version.
        const fresh = await onreload();
        if (fresh) {
          shown = fresh;
          base = fresh.base;
          expected = fresh.expected;
          list = changedMarked(fresh.rows, answer);
        }
        conflict = answer;
        refused = false;
        busy = false;
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      busy = false;
    }
  }

  /** "Apply my changes again": the user's changes on top of webmail's version, to check and confirm with OK. */
  function applyAgain() {
    if (!conflict) return;
    list = items(conflict.rows);
    base = conflict.base;
    expected = conflict.expected;
    conflict = null;
  }

  async function keepWebmail() {
    if (refused) await ondismiss();
    list = items(shown.rows);
    base = shown.base;
    expected = shown.expected;
    conflict = null;
    refused = false;
  }

  const quoted = (names: string[]) => names.map((n) => `“${n}”`).join(", ");

  function mineText(c: RulesConflict): string {
    const m = c.mine;
    const parts: string[] = [];
    if (m.edited.length) parts.push(`edited ${quoted(m.edited)}`);
    if (m.added.length) parts.push(`added ${quoted(m.added)}`);
    if (m.turnedOff.length) parts.push(`turned off ${quoted(m.turnedOff)}`);
    if (m.turnedOn.length) parts.push(`turned on ${quoted(m.turnedOn)}`);
    if (m.deleted.length) parts.push(`deleted ${quoted(m.deleted)}`);
    if (m.moved) parts.push("changed the order");
    if (m.blocked) parts.push("changed the blocked senders");
    let text = parts.length
      ? `You ${parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}` : parts[0]}.`
      : "Your changes were made on the earlier list.";
    if (m.overlap.length) {
      text += ` ${quoted(m.overlap)} ${m.overlap.length > 1 ? "were" : "was"} also changed in webmail.`;
    }
    return `${text} Apply my changes again puts yours on top of the new list; check it, then OK.`;
  }

  function keydown(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    if (confirming !== null) confirming = null;
    else if (viewing !== null) viewing = null;
    else if (editing !== null) editing = null;
    else oncancel();
  }
</script>

<svelte:window onkeydown={keydown} />

{#snippet ro(label: string, on: boolean, type: "checkbox" | "radio")}
  <!-- Read only, yet reached with Tab and read as such: a click changes nothing. -->
  <label class="choice"
    ><input
      {type}
      checked={on}
      aria-readonly="true"
      onclick={(e) => e.preventDefault()}
      onkeydown={(e) => {
        if (e.key.startsWith("Arrow") || e.key === " ") e.preventDefault();
      }}
    />
    {label}</label
  >
{/snippet}

<div
  class="backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={viewing !== null ? "View rule" : editing === null ? "Rules" : editing === -1 ? "New rule" : "Edit rule"}
>
  {#if viewing !== null && list[viewing]}
    {@const item = list[viewing]!}
    {@const p = item.parts}
    {@const strip = roStrip(item.reason, item.canToggle)}
    <div class="dialog narrow" data-rule-view={item.name}>
      <h2>View rule</h2>
      <div class="rs-strip" data-ro-strip>
        <Icon name="lock" size={14} />
        <div><b>{strip.title}</b><span>{strip.text}</span></div>
      </div>
      <div class="ro">
        <label>
          Rule name
          <input value={item.name} readonly aria-readonly="true" />
        </label>
        {#if !p || p.whole !== null}
          <fieldset>
            <legend>This rule<span class="tag">Set up in webmail</span></legend>
            <!-- svelte-ignore a11y_no_noninteractive_tabindex (it scrolls; Tab reaches it so the keys can) -->
<pre class="sieve" data-sieve tabindex="0" aria-label="Sieve text of the rule, read only">{p?.whole ?? item.summary}</pre>
            <p class="hint">NoMailer cannot show this as settings. It is kept exactly as written.</p>
          </fieldset>
        {:else}
          <fieldset>
            <legend>When a message arrives and</legend>
            {#each p.rule.conditions as condition, i (i)}
              <div class="row">
                <input class="kind" value={KINDS.find((k) => k.kind === condition.kind)?.label ?? condition.kind} readonly aria-readonly="true" aria-label="Condition" />
                {#if condition.kind !== "attachment"}
                  <input value={condition.text} readonly aria-readonly="true" aria-label="Text" />
                {/if}
              </div>
            {/each}
            {#if p.otherConditions.length > 0}
              <div class="lg">Also in this rule<span class="tag">Set up in webmail</span></div>
              <!-- svelte-ignore a11y_no_noninteractive_tabindex (it scrolls; Tab reaches it so the keys can) -->
<pre class="sieve" data-sieve="conditions" tabindex="0" aria-label="Sieve text of the conditions NoMailer cannot show as settings, read only">{p.otherConditions.join("\n")}</pre>
              <p class="hint">NoMailer cannot show this as a setting. It is kept exactly as written.</p>
            {:else}
              <p class="hint">{p.rule.conditions.length > 0 ? "All conditions must hold." : "The rule applies to every message."}</p>
            {/if}
          </fieldset>
          <fieldset>
            <legend>Do the following</legend>
            {@render ro("Mark as read", p.rule.markRead, "checkbox")}
            {@render ro("Flag the message", p.rule.flag, "checkbox")}
            {@render ro("Leave it where it is", p.rule.action === "keep", "radio")}
            {@render ro(p.rule.action === "move" ? `Move to folder: ${p.rule.folder}` : "Move to folder", p.rule.action === "move", "radio")}
            {@render ro("Delete (move to Trash)", p.rule.action === "delete", "radio")}
            {@render ro("Stop processing more rules", p.rule.stop, "checkbox")}
            {#if p.otherActions.length > 0}
              <div class="lg">Also in this rule<span class="tag">Set up in webmail</span></div>
              <!-- svelte-ignore a11y_no_noninteractive_tabindex (it scrolls; Tab reaches it so the keys can) -->
<pre class="sieve" data-sieve="actions" tabindex="0" aria-label="Sieve text of the actions NoMailer cannot show as settings, read only">{p.otherActions.join("\n")}</pre>
              <p class="hint">NoMailer cannot show this as a setting. It is kept exactly as written.</p>
            {/if}
          </fieldset>
        {/if}
      </div>
      <div class="buttons">
        {#if p?.copyable}
          <button type="button" data-duplicate-rule onclick={() => duplicate(item)}><Icon name="plus" size={14} /> Duplicate as new rule</button>
        {/if}
        <span class="grow"></span>
        <button class="primary" type="button" data-close-view onclick={() => (viewing = null)}>Close</button>
      </div>
    </div>
  {:else if editing !== null}
    <div class="dialog narrow">
      <h2>{editing === -1 ? "New rule" : "Edit rule"}</h2>
      {#if current.arrival}
        <!-- Rules that run here on new mail (card p5-14, D82): the form says so too. -->
        <div class="sync" data-arrival-rules>
          <Icon name="info" size={14} /><span>{ARRIVAL_DIALOG_LINE}</span><HelpTip label="About rules for this account" text={ARRIVAL_HELP} />
        </div>
      {/if}
      {#if draftWebmail}
        <div class="sync">
          <Icon name="info" size={14} /><span>Created in webmail</span><HelpTip label="About this rule" text={EDIT_HELP} />
        </div>
      {/if}
      {#if copyNote}
        <p class="hint" data-not-copied>{copyNote}</p>
      {/if}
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
        <button type="button" onclick={() => draft.conditions.push({ kind: "subject", text: "" })}>Add a condition</button>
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
          <select
            value={draft.folder}
            disabled={draft.action !== "move"}
            aria-label="Folder"
            aria-invalid={draftMissing}
            class:invalid={draftMissing}
            onchange={folderChosen}
          >
            {#if draftMissing}
              <option value="" disabled>Choose a folder</option>
            {:else if draft.action === "move" && draft.folder && !current.folders.includes(draft.folder)}
              <option value={draft.folder}>{draft.folder}</option>
            {/if}
            {#each picker as entry, i (entry.kind + entry.value + i)}
              {#if entry.kind === "separator"}
                <option disabled value={"\u0000sep" + i}>──────────</option>
              {:else if entry.kind === "new"}
                <option value={NEW_FOLDER}>{entry.label}</option>
              {:else}
                <option value={entry.value}>{"\u00a0\u00a0\u00a0".repeat(entry.depth)}{entry.label}</option>
              {/if}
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
    </div>
  {:else}
    <div class="dialog">
      <h2>Rules</h2>
      {#if current.arrival}
        <div class="sync" data-arrival-rules>
          <Icon name="info" size={14} /><span>{ARRIVAL_DIALOG_LINE}</span><HelpTip label="About rules for this account" text={ARRIVAL_HELP} />
        </div>
      {:else if current.local}
        <div class="sync" data-local-rules>
          <Icon name="computer" size={14} /><span>{LOCAL_LINE}</span><HelpTip label="About rules for this account" text={LOCAL_HELP} />
        </div>
      {:else}
        <div class="sync">
          <Icon name="sync" size={14} /><span>Runs on the server · synced with webmail</span><HelpTip label="About rules and webmail" text={SYNC_HELP} />
        </div>
      {/if}
      {#if conflict}
        <div class="notice changed" role="status">
          <Icon name="info" />
          <div>
            <b>Rules changed in webmail. The list has been reloaded.</b>
            Your changes were not saved.<HelpTip label="Your unsaved changes" text={mineText(conflict)} />
            <div class="acts">
              <button type="button" class="sm" onclick={applyAgain}>Apply my changes again</button>
              <button type="button" class="sm quiet" onclick={() => void keepWebmail()}>Keep the webmail version</button>
            </div>
          </div>
        </div>
      {:else if shown.error}
        <p role="alert" class="error">
          The last change was not made: {shown.error} The rules shown are the server's.
          <button type="button" class="link" onclick={() => void ondismiss()}>Dismiss</button>
        </p>
      {/if}
      {#if shown.pending && !conflict}
        <p class="hint">A change is waiting to be sent to the server.</p>
      {/if}

      {#if shown.unreadable}
        <p class="warn">
          NoMailer cannot read the rules script “{shown.unreadable.name}” on the server, so it cannot change it. It is shown
          below, read-only. Change the rules in webmail.
        </p>
        <pre class="script">{shown.unreadable.text}</pre>
        <div class="buttons">
          <button type="button" onclick={oncancel}>Close</button>
        </div>
      {:else if shown.reserved && !replacing}
        <p class="warn">
          The server's own script for automatic replies, “{shown.reserved.name}”, is active on this account, so the rules
          below do not run. It is shown below, read-only.
        </p>
        <pre class="script">{shown.reserved.text}</pre>
        <p class="hint">
          The rules run again by themselves once Automatic replies are switched off. Replacing the script now makes your
          rules the active ones and stops the automatic reply; the script stays on the server, inactive.
        </p>
        <div class="buttons">
          <button type="button" onclick={() => (replacing = true)}>Replace it with my rules…</button>
          <button type="button" onclick={oncancel}>Close</button>
        </div>
      {:else}
        {#if replacing && shown.reserved}
          <p class="warn">
            Saving will replace the active script “{shown.reserved.name}” and stop the automatic reply. It stays on the
            server, inactive.
          </p>
        {/if}
        {#if list.length === 0}
          <p class="hint">There are no rules yet.</p>
        {:else}
          <ol class="list" aria-label="Rules">
            {#each list as item, i (item.key)}
              <li class:off={!item.enabled} class:chg={item.changed} data-rule={item.name} ondblclick={() => (item.rule ? edit(i) : view(i))}>
                <input
                  type="checkbox"
                  checked={item.enabled}
                  disabled={!item.canToggle}
                  title={item.canToggle ? (item.enabled ? "On" : "Off") : "This rule can only be switched in webmail."}
                  onchange={(e) => toggle(item, e.currentTarget.checked)}
                  aria-label="Turn on {item.name}"
                />
                <span class="t">
                  <span class="tl">
                    <b>{item.name}</b>
                    {#if item.rule === null}
                      <span class="tag">Created in webmail</span>
                      {#if item.reason}<HelpTip label="Why this rule is read-only" text={`${item.reason} ${KEEP_HELP}`} />{/if}
                    {/if}
                    {#if item.changed}<span class="tag chg">Changed in webmail</span>{/if}
                    {#if folderNotFound(item.rule, current)}<span class="tag missing" data-folder-missing>Folder not found</span>{/if}
                  </span>
                  <small>{summaryOf(item)}</small>
                </span>
                <span class="a">
                  <button type="button" class="ib" onclick={() => move(i, -1)} disabled={i === 0} aria-label="Move up" title="Move up">
                    <span class="up"><Icon name="chevronDown" size={14} /></span>
                  </button>
                  <button type="button" class="ib" onclick={() => move(i, 1)} disabled={i === list.length - 1} aria-label="Move down" title="Move down">
                    <Icon name="chevronDown" size={14} />
                  </button>
                  {#if item.rule}
                    <button type="button" class="sm" onclick={() => edit(i)} aria-label="Edit {item.name}">Edit…</button>
                  {:else}
                    <button type="button" class="sm" data-view-rule onclick={() => view(i)} aria-label="View {item.name}" title="Read only. Edit this rule in webmail."
                      >View…</button
                    >
                  {/if}
                  <button type="button" class="sm quiet" onclick={() => remove(i)} aria-label="Delete {item.name}">Delete</button>
                </span>
              </li>
            {/each}
          </ol>
        {/if}
        {#if error}
          <p role="alert" class="error">{error}</p>
        {/if}
        <div class="foot">
          <button type="button" onclick={add}><Icon name="plus" size={14} /> New rule…</button>
          <span class="grow"></span>
          <button type="button" onclick={oncancel}>Cancel</button>
          <button class="primary" type="button" onclick={submit} disabled={busy}>{busy ? "Saving…" : "OK"}</button>
        </div>
      {/if}
    </div>
  {/if}
  {#if confirming !== null && list[confirming]}
    {@const doomed = list[confirming]}
    <div class="backdrop confirm" role="alertdialog" aria-modal="true" aria-label="Delete rule">
      <div class="dialog narrow">
        <h2>Delete this rule?</h2>
        <p>“{doomed?.name}” was created in webmail; it is removed there too.</p>
        <div class="buttons">
          <button type="button" onclick={() => (confirming = null)}>Cancel</button>
          <button type="button" class="primary danger" onclick={confirmRemove}>Delete</button>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .dialog {
    width: min(40rem, 94vw);
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .dialog.narrow {
    width: min(34rem, 94vw);
  }
  h2 {
    margin: 0;
  }
  .sync {
    display: flex;
    gap: 6px;
    align-items: center;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
    margin: -4px 0 2px;
  }
  .notice.changed {
    display: flex;
    gap: var(--space-3);
    align-items: flex-start;
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--sun-line);
    background: var(--sun-soft);
    border-radius: var(--radius-md);
    font-size: var(--text-md);
  }
  .notice.changed b {
    display: block;
  }
  .acts {
    display: flex;
    gap: var(--space-3);
    margin-top: var(--space-3);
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
  .row input[aria-label="Text"] {
    flex: 1;
    min-width: 0;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
  }
  .list li {
    display: grid;
    grid-template-columns: 22px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: center;
    padding: 8px 10px 8px 12px;
    border-top: 1px solid var(--line);
    background: var(--surface);
  }
  .list li:first-child {
    border-top: 0;
    border-radius: var(--radius-md) var(--radius-md) 0 0;
  }
  .list li:last-child {
    border-radius: 0 0 var(--radius-md) var(--radius-md);
  }
  .list li:only-child {
    border-radius: var(--radius-md);
  }
  .list li.chg {
    box-shadow: inset 3px 0 0 var(--sun-line);
  }
  .t {
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .tl {
    display: flex;
    align-items: center;
    min-width: 0;
  }
  .tl b {
    font-weight: 600;
    font-size: var(--text-md);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .t small {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  li.off .tl b,
  li.off .t small {
    color: var(--text-tertiary);
  }
  .tag {
    flex: none;
    display: inline-block;
    margin-left: 6px;
    font-size: 10.5px;
    font-weight: 650;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--surface-sunken);
    color: var(--text-secondary);
    box-shadow: inset 0 0 0 1px var(--line-strong);
  }
  .tag.chg {
    background: var(--sun-soft);
    color: var(--text);
    box-shadow: inset 0 0 0 1px var(--sun-line);
  }
  .tag.missing {
    background: var(--sun-soft);
    color: var(--text);
    box-shadow: inset 0 0 0 1px var(--sun-line);
  }
  select.invalid {
    border-color: var(--danger);
    box-shadow: 0 0 0 1px var(--danger);
  }
  .a {
    display: flex;
    gap: 4px;
    align-items: center;
  }
  /* Row actions as the approved screen settings-rules-webmail draws them:
     borderless 26px arrows, then Edit… and Delete of the same height, all
     centred on one line. */
  .ib {
    width: 26px;
    height: 26px;
    min-height: 26px;
    padding: 0;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .ib:hover:not(:disabled) {
    background: var(--surface-hover, var(--surface-sunken));
    color: var(--text);
  }
  .ib:disabled {
    opacity: 0.4;
  }
  .up {
    display: grid;
    transform: rotate(180deg);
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
  .buttons,
  .foot {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
  .confirm {
    z-index: 60;
  }
  /* View rule (card ux-68, settings-rule-view-webmail): the edit form locked. */
  .rs-strip {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    padding: 8px 10px;
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    box-shadow: inset 0 0 0 1px var(--line-strong);
    color: var(--text);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .rs-strip :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--text-secondary);
  }
  .rs-strip b {
    display: block;
    font-size: var(--text-md);
    font-weight: 650;
  }
  .rs-strip span {
    color: var(--text-secondary);
  }
  .ro {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .ro input:not([type="checkbox"], [type="radio"]) {
    background: var(--surface-sunken);
    color: var(--text-secondary);
    border-color: var(--line);
  }
  .ro input.kind {
    flex: none;
    width: 12rem;
  }
  .ro label.choice {
    color: var(--text-secondary);
  }
  .ro input[type="checkbox"],
  .ro input[type="radio"] {
    opacity: 0.55;
  }
  .ro legend .tag,
  .lg .tag {
    margin-left: 6px;
  }
  .lg {
    font-size: var(--text-md);
    margin-top: var(--space-2);
  }
  .sieve {
    margin: 0;
    padding: 8px 10px;
    max-height: 96px;
    overflow: auto;
    border-radius: var(--radius-sm);
    background: var(--surface-sunken);
    box-shadow: inset 0 0 0 1px var(--line);
    font:
      12px/1.5 ui-monospace,
      SFMono-Regular,
      Menlo,
      Consolas,
      monospace;
    color: var(--text);
    white-space: pre-wrap;
    word-break: break-word;
    user-select: text;
  }
  button.sm {
    height: 26px;
    min-height: 26px;
    padding: 0 8px;
    font-size: var(--text-sm);
    line-height: 1;
  }
</style>
