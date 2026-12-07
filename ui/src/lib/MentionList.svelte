<script lang="ts">
  /**
   * The people an @mention offers (card ux-97, D96; screen
   * `cmpx-mention-suggest`), drawn below the cursor like the To field's
   * autocomplete: sections, an avatar and two lines per row, and the keys
   * at the foot. The editor keeps the focus; the composer passes the keys on.
   */
  import type { Suggestion } from "../bridge";
  import { initials, senderTint } from "./format";
  import { MENTION_SECTIONS } from "./mention";

  let {
    items,
    active,
    x,
    y,
    onchoose,
    onhover,
  }: {
    /** In the order of `mentionOrder`. */
    items: Suggestion[];
    active: number;
    /** Where the list starts, in window coordinates. */
    x: number;
    y: number;
    onchoose: (s: Suggestion) => void;
    onhover: (index: number) => void;
  } = $props();
</script>

<div class="mention" style="left: {x}px; top: {y}px" role="presentation">
  <ul id="nm-mention-list" role="listbox" aria-label="People to mention">
    {#each MENTION_SECTIONS as sec (sec.kind)}
      {@const rows = items.map((s, index) => ({ s, index })).filter((r) => r.s.kind === sec.kind)}
      {#if rows.length > 0}
        <li class="section" role="presentation">{sec.title}</li>
        {#each rows as { s, index } (s.email)}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <li
            id="nm-mention-{index}"
            role="option"
            aria-selected={index === active}
            class:active={index === active}
            onmousedown={(e) => {
              e.preventDefault();
              onchoose(s);
            }}
            onmousemove={() => onhover(index)}
          >
            <span class="avatar tint-{senderTint({ name: s.name, email: s.email })}" aria-hidden="true">{initials({ name: s.name, email: s.email })}</span>
            <span class="lines">
              <span class="primary-line">{s.name ?? s.email}</span>
              {#if s.name}<span class="secondary-line">{[s.email, s.detail].filter(Boolean).join(" · ")}</span>{/if}
            </span>
          </li>
        {/each}
      {/if}
    {/each}
  </ul>
  <div class="keys" aria-hidden="true"><span>↑↓ to choose</span><span>↩ to mention</span><span>esc to keep typing</span></div>
</div>

<style>
  .mention {
    position: fixed;
    z-index: 30;
    box-sizing: border-box;
    width: min(22rem, calc(100vw - 16px));
    padding: var(--space-2);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 18rem;
    overflow-y: auto;
  }
  .section {
    padding: var(--space-3) var(--space-3) var(--space-2);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  [role="option"] {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: 44px;
    box-sizing: border-box;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    cursor: default;
  }
  [role="option"].active {
    background: var(--accent);
    color: var(--accent-text);
  }
  [role="option"].active .secondary-line {
    color: var(--accent-text);
    opacity: 0.85;
  }
  .avatar {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-full);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
  }
  .tint-1 {
    background: var(--cal-1-soft);
    color: var(--cal-1-text);
  }
  .tint-2 {
    background: var(--cal-2-soft);
    color: var(--cal-2-text);
  }
  .tint-3 {
    background: var(--cal-3-soft);
    color: var(--cal-3-text);
  }
  .tint-4 {
    background: var(--cal-4-soft);
    color: var(--cal-4-text);
  }
  .lines {
    display: grid;
    min-width: 0;
  }
  .primary-line {
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
  }
  .secondary-line {
    overflow: hidden;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .keys {
    display: flex;
    gap: var(--space-4);
    margin-top: var(--space-2);
    padding: var(--space-2) var(--space-3) var(--space-1);
    border-top: 1px solid var(--line);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }
</style>
