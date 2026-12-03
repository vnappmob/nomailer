<script lang="ts" module>
  import type { IconName } from "./Icon.svelte";

  /** One step of the diagram (card ux-62, "icon diagrams"). */
  export interface FlowNode {
    icon: IconName;
    label: string;
    /** done: passed; now: waiting on someone (amber, larger); bad: failed; later: not reached. */
    state: "done" | "now" | "bad" | "later";
    /** The small mark on the icon. */
    badge?: "ok" | "no" | "wait";
    /** A chip under the label. */
    chip?: { tone: "wait" | "no"; text: string };
  }
</script>

<script lang="ts">
  /**
   * A row of icons joined by arrows that shows where a sign-in stopped, with
   * one sentence and an optional "Why?" fold (mockups
   * `settings-add-account-microsoft-admin`, `-no-smtp` and
   * `settings-acct-sheet-signin-error-microsoft`). Amber when someone else
   * must act, red when the sign-in expired.
   */
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    tone,
    nodes,
    arrows,
    caption,
    fork,
    children,
    whyTitle,
    whyHint,
    why,
  }: {
    tone: "sun" | "bad";
    nodes: FlowNode[];
    /** One per gap between nodes (and one before `fork`): done, cut (dashed red) or plain. */
    arrows: ("done" | "cut" | "")[];
    caption: string;
    /** Drawn after the last node, as the end of the row (the two branches of no-smtp). */
    fork?: Snippet;
    /** Under the caption (the link row of the admin step). */
    children?: Snippet;
    whyTitle?: string;
    whyHint?: string;
    why?: Snippet;
  } = $props();

  const BADGE = { ok: "check", no: "close", wait: "clock" } as const;
</script>

<div class="flowbox" class:bad={tone === "bad"} data-oauth-diagram={tone}>
  <div class="flow" class:center={!!fork} role="list">
    {#each nodes as n, i (n.label)}
      {#if i > 0}<span class="arrow {arrows[i - 1] ?? ''}" aria-hidden="true"></span>{/if}
      <div class="node {n.state}" role="listitem">
        <span class="fi" aria-hidden="true"
          ><Icon name={n.icon} size={n.state === "now" ? 26 : 22} />{#if n.badge}<span class="fb {n.badge}"
              ><Icon name={BADGE[n.badge]} size={11} /></span
            >{/if}</span
        >
        <b>{n.label}</b>
        {#if n.chip}<span class="chip {n.chip.tone}">{n.chip.text}</span>{/if}
      </div>
    {/each}
    {#if fork}
      <span class="arrow {arrows[nodes.length - 1] ?? ''}" aria-hidden="true"></span>
      <div class="fork" role="listitem">{@render fork()}</div>
    {/if}
  </div>
  <p class="cap">{caption}</p>
  {@render children?.()}
  {#if why && whyTitle}
    <details class="why">
      <summary><Icon name="chevronRight" size={12} />{whyTitle}{#if whyHint}<span class="hint">{whyHint}</span>{/if}</summary>
      <div class="why-body">{@render why()}</div>
    </details>
  {/if}
</div>

<style>
  .flowbox {
    border: 1px solid var(--sun-line);
    border-radius: var(--radius-md);
    background: var(--surface);
    overflow: hidden;
  }
  .flowbox.bad {
    border-color: color-mix(in srgb, var(--danger) 40%, var(--line));
  }
  .flow {
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding: 16px 12px 6px;
  }
  .flow.center {
    align-items: center;
    padding-bottom: 12px;
  }
  .node {
    display: grid;
    justify-items: center;
    gap: 6px;
    width: 132px;
    text-align: center;
  }
  .flow.center .node {
    width: 88px;
  }
  .node > b {
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    color: var(--text);
    line-height: 1.25;
  }
  .fi {
    position: relative;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--surface-sunken);
    color: var(--text-secondary);
    border: 1px solid var(--line);
    box-sizing: border-box;
  }
  .fi :global(svg) {
    stroke-width: 1.4;
  }
  .fb {
    position: absolute;
    right: -3px;
    bottom: -3px;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    border: 2px solid var(--surface);
  }
  .fb :global(svg) {
    stroke-width: 2.2;
  }
  .fb.ok {
    background: var(--success);
    color: var(--surface);
  }
  .fb.no {
    background: var(--danger);
    color: var(--surface);
  }
  .fb.wait {
    background: var(--sun-text);
    color: var(--surface);
  }
  .node.done .fi {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    border-color: transparent;
  }
  .node.now .fi {
    width: 52px;
    height: 52px;
    margin-top: -4px;
    background: var(--sun-soft);
    color: var(--sun-text);
    border: 2px solid var(--sun-line);
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--sun-soft) 60%, transparent);
  }
  .node.bad .fi {
    background: var(--danger-soft);
    color: var(--danger);
    border-color: transparent;
  }
  .node.later {
    opacity: 0.55;
  }
  .arrow {
    flex: 1 1 0;
    min-width: 28px;
    max-width: 72px;
    height: 2px;
    margin-top: 21px;
    background: var(--line-strong);
    position: relative;
  }
  .flow.center .arrow {
    margin-top: 0;
    align-self: center;
    margin-bottom: 22px;
    min-width: 16px;
    max-width: 36px;
  }
  .arrow::after {
    content: "";
    position: absolute;
    right: -1px;
    top: -4px;
    border: 5px solid transparent;
    border-left: 6px solid var(--line-strong);
    border-right: 0;
  }
  .arrow.done {
    background: var(--accent);
  }
  .arrow.done::after {
    border-left-color: var(--accent);
  }
  .arrow.cut {
    background: repeating-linear-gradient(90deg, var(--danger) 0 5px, transparent 5px 9px);
  }
  .arrow.cut::after {
    border-left-color: var(--danger);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    height: 20px;
    padding: 0 8px;
    border-radius: 10px;
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    white-space: nowrap;
    box-sizing: border-box;
  }
  .chip.wait {
    background: var(--sun-soft);
    color: var(--sun-text);
    border: 1px solid var(--sun-line);
  }
  .chip.no {
    background: var(--danger-soft);
    color: var(--danger);
  }
  .fork {
    display: grid;
    gap: 8px;
    flex: 1 1 auto;
    min-width: 0;
  }
  .cap {
    margin: 0;
    padding: 4px 16px 12px;
    text-align: center;
    color: var(--text);
    font-size: var(--text-md);
    line-height: 1.4;
  }
  .why {
    border-top: 1px solid var(--line);
    background: var(--surface-sunken);
  }
  .why summary {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 9px 14px;
    color: var(--text-secondary);
    font-size: var(--text-sm);
    font-weight: var(--weight-strong);
    list-style: none;
    cursor: default;
  }
  .why summary::-webkit-details-marker {
    display: none;
  }
  .why summary :global(svg) {
    transition: transform var(--duration-fast) var(--ease);
  }
  .why[open] summary :global(svg) {
    transform: rotate(90deg);
  }
  .why .hint {
    margin-left: auto;
    font-weight: normal;
    color: var(--text-tertiary);
  }
  .why-body {
    padding: 0 14px 10px 32px;
    color: var(--text-secondary);
    font-size: var(--text-sm);
    line-height: 1.45;
    display: grid;
    gap: 6px;
  }
  .why-body :global(p),
  .why-body :global(ul),
  .why-body :global(ol) {
    margin: 0;
  }
  .why-body :global(ul),
  .why-body :global(ol) {
    padding-left: 18px;
  }
</style>
