<script lang="ts">
  import { onMount } from "svelte";
  import type { Suggestion } from "../bridge";
  import { initials, senderTint } from "./format";

  /**
   * "Check names" (card ux-95, `cmp-rcpt-check-names`): a name typed in a
   * recipient field matches more than one person; the user chooses one.
   */
  let {
    text,
    options,
    step,
    total,
    sending,
    onchoose,
    oncancel,
  }: {
    text: string;
    options: Suggestion[];
    step: number;
    total: number;
    /** Send continues after the choice. */
    sending: boolean;
    onchoose: (s: Suggestion) => void;
    oncancel: () => void;
  } = $props();

  let chosen = $state(0);
  let ok: HTMLButtonElement | undefined = $state();
  const sourceOf = (s: Suggestion) => (s.kind === "contact" || s.kind === "group" ? "Contacts" : s.kind === "recent" ? "Recent" : "Directory");

  onMount(() => ok?.focus());

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      chosen = (chosen + (e.key === "ArrowDown" ? 1 : options.length - 1)) % options.length;
    }
  }
</script>

<div class="scrim" role="presentation">
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="check-names-title" tabindex="-1" onkeydown={keydown}>
    <h2 id="check-names-title">Check names</h2>
    <p class="hint">More than one person matches “{text}”. Choose who should get this message.</p>
    <div class="list" role="radiogroup" aria-label="People matching {text}">
      {#each options as s, i (i)}
        <button
          type="button"
          role="radio"
          aria-checked={i === chosen}
          class="option"
          class:on={i === chosen}
          onclick={() => (chosen = i)}
          ondblclick={() => onchoose(s)}
        >
          <span class="avatar tint-{senderTint({ name: s.name, email: s.email || (s.name ?? '') })}" aria-hidden="true">{initials({ name: s.name, email: s.email })}</span>
          <span class="lines">
            <b>{s.name ?? s.email}</b>
            <small>{s.kind === "group" ? (s.detail ?? "") : [s.name ? s.email : null, s.detail].filter(Boolean).join(" · ")}</small>
          </span>
          <span class="source">{sourceOf(s)}</span>
        </button>
      {/each}
    </div>
    <p class="step">{step} of {total}{sending ? " · Send continues after you choose." : ""}</p>
    <div class="actions">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button type="button" class="primary" bind:this={ok} onclick={() => {
          const s = options[chosen];
          if (s) onchoose(s);
        }}>OK</button>
    </div>
  </div>
</div>

<style>
  .scrim {
    position: absolute;
    inset: 0;
    z-index: 30;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--text) 30%, transparent);
  }
  .dialog {
    box-sizing: border-box;
    width: min(26rem, calc(100% - 2 * var(--space-5)));
    padding: var(--space-5);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
  }
  h2 {
    margin: 0 0 var(--space-3);
    font-size: var(--text-lg);
  }
  .hint {
    margin: 0 0 var(--space-4);
    font-size: var(--text-md);
    color: var(--text-secondary);
  }
  .list {
    display: grid;
    gap: var(--space-2);
  }
  .option {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    padding: var(--space-2) var(--space-3);
    text-align: left;
    border: 1px solid var(--line);
    background: transparent;
    border-radius: var(--radius-md);
  }
  .option.on {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .avatar {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-full);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
  }
  .tint-1 { background: var(--cal-1-soft); color: var(--cal-1-text); }
  .tint-2 { background: var(--cal-2-soft); color: var(--cal-2-text); }
  .tint-3 { background: var(--cal-3-soft); color: var(--cal-3-text); }
  .tint-4 { background: var(--cal-4-soft); color: var(--cal-4-text); }
  .lines {
    display: grid;
    min-width: 0;
    flex: 1;
  }
  .lines small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .source {
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }
  .step {
    margin: var(--space-4) 0 0;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--space-4);
  }
</style>
