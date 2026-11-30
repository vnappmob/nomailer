<script lang="ts">
  // The modal sheet of Settings (design reference: `.dlg.sx-sheet`): a header
  // with an icon tile, a step line, the title, a hint and a close button; a
  // body; and a footer on --surface-sunken for the actions. It owns what every
  // modal needs: Escape closes, Tab stays inside, the page behind does not
  // scroll, and the focus goes back to what opened it. With `tabs` and
  // `panel` (Account details, card ux-65) a tab bar sits under the header and
  // the content draws its own body and footer, which change with the tab.
  import type { Snippet } from "svelte";
  import { onMount } from "svelte";
  import { focusOrigin } from "./focusOrigin";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./Icon.svelte";

  let {
    icon = "user",
    step,
    title,
    hint,
    label,
    onclose,
    onsubmit,
    children,
    footer,
    lead,
    status,
    width,
    tabs,
    panel = false,
  }: {
    icon?: IconName;
    /** The small line over the title, such as "Add account · step 2 of 2". */
    step?: string;
    title: string;
    hint?: string;
    /** Names the dialog when `title` is not what it is about. */
    label?: string;
    onclose: () => void;
    /** Given, the header, body and footer are one form and the footer's submit button submits it. */
    onsubmit?: (e: SubmitEvent) => void;
    children: Snippet;
    footer?: Snippet;
    /** Replaces the icon tile (the initials ring of Account details). */
    lead?: Snippet;
    /** Shown at the right of the header, before the close button. */
    status?: Snippet;
    /** The dialog's width, as CSS; default 500px. */
    width?: string;
    /** A tab bar under the header. */
    tabs?: Snippet;
    /** The content is a body and a footer of its own: no padding, no scrolling, and `footer` is not used. */
    panel?: boolean;
  } = $props();

  let dialogEl = $state<HTMLElement | null>(null);
  const uid = $props.id();

  const restoreFocus = focusOrigin();

  /** The sheet covers the whole window: it is moved out of the page, whose children have a width limit. */
  function toBody(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  const FOCUSABLE =
    "button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), summary, [href], [tabindex]:not([tabindex='-1'])";

  function focusable(): HTMLElement[] {
    if (!dialogEl) return [];
    return Array.from(dialogEl.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
      (el) => el.offsetParent !== null && !el.closest("details:not([open]) > :not(summary)"),
    );
  }

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape" && !e.defaultPrevented) {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    } else if (e.key === "Tab") {
      const items = focusable();
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      const active = document.activeElement;
      if (e.shiftKey && (active === first || active === dialogEl)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (active === last || !dialogEl?.contains(active))) {
        e.preventDefault();
        first.focus();
      }
    }
  }

  onMount(() => {
    const body = dialogEl?.querySelector<HTMLElement>(".bd");
    // A text field first, as the user types there; else the first control.
    const first =
      body?.querySelector<HTMLElement>("[data-autofocus]") ??
      body?.querySelector<HTMLElement>(
        "input:not([disabled]):not([readonly]):not([type=radio]):not([type=checkbox])",
      ) ?? body?.querySelector<HTMLElement>("select:not([disabled]), button:not([disabled])");
    // After the sheet has been moved to the body, which would drop the focus.
    setTimeout(() => (first ?? dialogEl)?.focus(), 0);
    // The page behind keeps its place while the sheet is open.
    const overflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = overflow;
      restoreFocus();
    };
  });
</script>

{#snippet frame()}
  <div class="hd">
    {#if lead}
      {@render lead()}
    {:else}
      <span class="tile" aria-hidden="true"><Icon name={icon} /></span>
    {/if}
    <div class="titles">
      {#if step}<div class="step">{step}</div>{/if}
      <h2 id="{uid}-title">{title}</h2>
      {#if hint}<p class="help" id="{uid}-hint">{hint}</p>{/if}
    </div>
 {#if status}<div class="status">{@render status()}</div>{/if}
    <button type="button" class="icon-button close" aria-label="Close" onclick={onclose}><Icon name="close" /></button>
  </div>
  {#if tabs}{@render tabs()}{/if}
  <div class="bd" class:panel>{@render children()}</div>
  {#if footer && !panel}<div class="sft">{@render footer()}</div>{/if}
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions (Escape closes and Tab stays inside, as in a modal dialog) -->
<div class="backdrop sheet-backdrop" onkeydown={keys} use:toBody>
  <div
    class="dialog sheet"
    style:width={width}
    role="dialog"
    aria-modal="true"
    aria-label={label}
    aria-labelledby={label ? undefined : `${uid}-title`}
    aria-describedby={hint ? `${uid}-hint` : undefined}
    tabindex="-1"
    bind:this={dialogEl}
  >
    {#if onsubmit}
      <form class="frame" {onsubmit}>{@render frame()}</form>
    {:else}
      <div class="frame">{@render frame()}</div>
    {/if}
  </div>
</div>

<style>
  .sheet-backdrop {
    /* Above the embedded Settings dialog (z-index 40). */
    z-index: 60;
    overscroll-behavior: contain;
  }
  .sheet {
    width: min(500px, 94vw);
    padding: 0;
    display: flex;
    flex-direction: column;
    overscroll-behavior: contain;
  }
  .frame {
    display: contents;
  }
  .hd {
    display: flex;
    gap: var(--space-4);
    align-items: flex-start;
    padding: var(--space-5) var(--space-5) var(--space-1) var(--space-6);
  }
  .tile {
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-md);
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .titles {
    min-width: 0;
    flex: 1;
  }
  .status {
    flex: none;
    margin-left: auto;
  }
  .status + .close {
    margin-left: 0;
  }
  .step {
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-tertiary);
  }
  h2 {
    margin: 0 0 var(--space-1);
  }
  .help {
    margin: 0;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .close {
    flex: none;
    display: grid;
    place-items: center;
    width: 28px;
    min-height: 28px;
    height: 28px;
    padding: 0;
    margin: calc(-1 * var(--space-1)) 0 0 auto;
    border: none;
    border-radius: var(--radius-md);
    background: transparent;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .close:hover {
    background: var(--surface-hover);
    color: var(--text);
  }
  .bd {
    display: grid;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-6) 0;
    overflow: auto;
  }
  .sft {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    justify-content: flex-end;
    margin-top: var(--space-4);
    padding: var(--space-3) var(--space-6) var(--space-4);
    border-top: 1px solid var(--line);
    background: var(--surface-sunken);
  }
  .bd:last-child {
    padding-bottom: var(--space-5);
  }
  .bd.panel {
    display: flex;
    flex-direction: column;
    gap: 0;
    padding: 0;
    overflow: hidden;
  }
  .sft :global(.lnk) {
    margin-right: auto;
  }
</style>
