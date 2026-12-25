<script lang="ts">
  import type { ComposerOpen, CoreBridge, Draft } from "../bridge";
  import type { FromGroup } from "./fromAccounts";
  import Composer from "./Composer.svelte";
  import Icon from "./Icon.svelte";
  import { isNarrow, titleFor, type Panel } from "./composerDock";
  import type { SignaturePlacement } from "./signature";

  /**
   * The floating composers of the web client (card p3-04): the existing
   * composer in panels docked bottom-right. State and rules are in
   * `composerDock.ts`; see "P4: floating composer in the web client" in
   * docs/02-architecture.md. Minimised panels stay mounted, hidden, so the
   * editor keeps its content and the autosave keeps running.
   */
  let {
    bridge,
    panels,
    drafts,
    width,
    signaturePlacement,
    onminimise,
    onrestore,
    onmaximise,
    onescape,
    onsubject,
    onfinished,
  }: {
    bridge: CoreBridge;
    panels: Panel[];
    /** The draft and the sending addresses of each open panel, by draft id. */
    /** `openWith`: what the composer opens with (cards ux-120, ux-141). */
    drafts: Record<number, { draft: Draft; from: FromGroup[]; openWith?: ComposerOpen }>;
    /** The window width in pixels. */
    width: number;
    signaturePlacement: SignaturePlacement;
    onminimise: (draftId: number) => void;
    onrestore: (draftId: number) => void;
    onmaximise: (draftId: number) => void;
    onescape: (draftId: number) => void;
    onsubject: (draftId: number, subject: string) => void;
    /** The panel is done: its draft was sent, discarded or saved and closed. */
    onfinished: (draftId: number, reason: "sent" | "closed" | "discarded") => void;
  } = $props();

  const narrow = $derived(isNarrow(width));
  const maximised = $derived(panels.find((p) => p.mode === "maximised") ?? null);
  const composers: Record<number, { requestClose: () => Promise<void> } | undefined> = {};
  // Newest at the corner, so the row grows leftwards from it.
  const ordered = $derived([...panels].reverse());

  /** Moves focus into a panel that has just been shown: the first empty of To and Subject, else the editor. */
  function focusWhenShown(node: HTMLElement, mode: Panel["mode"]) {
    let last: Panel["mode"] | null = null;
    function run(next: Panel["mode"]) {
      // Minimising from the keyboard leaves focus on the panel's own title bar, which restores it.
      if (next === "minimised" && last !== null && last !== next && node.contains(document.activeElement)) {
        queueMicrotask(() => node.querySelector<HTMLElement>("button.title")?.focus());
      }
      if (next !== "minimised" && last !== next) {
        queueMicrotask(() => {
          const to = node.querySelector<HTMLInputElement>("input[id$='-to']");
          const subject = node.querySelector<HTMLInputElement>("input[id$='-subject']");
          const target =
            to && to.closest(".field")?.querySelector(".chip") === null && to.value === ""
              ? to
              : subject && subject.value === ""
                ? subject
                : node.querySelector<HTMLElement>(".ProseMirror");
          target?.focus();
        });
      }
      last = next;
    }
    run(mode);
    return { update: run };
  }

  function keydown(event: KeyboardEvent, id: number) {
    // Anything inside that handled Escape (suggestions, the link field) has stopped it.
    if (event.key === "Escape" && !event.defaultPrevented) {
      event.preventDefault();
      onescape(id);
    }
  }
</script>

<div class="dock" class:narrow>
  <!-- Inside the dock, so the scrim covers the other panels and the maximised one stays above it. -->
  {#if maximised}
    <div class="scrim" aria-hidden="true"></div>
  {/if}
  {#each ordered as panel (panel.draftId)}
    {@const entry = drafts[panel.draftId]}
    {@const title = titleFor(panel.subject)}
    {#if entry}
      <div
        class="panel"
        class:minimised={panel.mode === "minimised"}
        class:maximised={panel.mode === "maximised"}
        role="dialog"
        aria-label={title}
        aria-modal="false"
        tabindex="-1"
        data-draft={panel.draftId}
        onkeydown={(e) => keydown(e, panel.draftId)}
        use:focusWhenShown={panel.mode}
      >
        <header class="bar">
          {#if panel.mode === "minimised"}
            <button class="title" onclick={() => onrestore(panel.draftId)} title="Restore {title}">{title}</button>
          {:else}
            <span class="title" title={title}>{title}</span>
          {/if}
          {#if panel.mode === "minimised"}
            <button class="quiet icon-only" title="Restore" aria-label="Restore" onclick={() => onrestore(panel.draftId)}><Icon name="chevronDown" /></button>
          {:else}
            <button class="quiet icon-only" title="Minimise" aria-label="Minimise" onclick={() => onminimise(panel.draftId)}><Icon name="minimise" /></button>
            {#if !narrow}
              <button
                class="quiet icon-only"
                title={panel.mode === "maximised" ? "Restore size" : "Maximise"}
                aria-label={panel.mode === "maximised" ? "Restore size" : "Maximise"}
                onclick={() => onmaximise(panel.draftId)}
              ><Icon name={panel.mode === "maximised" ? "restore" : "maximise"} /></button>
            {/if}
          {/if}
          <button class="quiet icon-only" title="Save and close" aria-label="Save and close" onclick={() => void composers[panel.draftId]?.requestClose()}><Icon name="close" /></button>
        </header>
        <div class="body" hidden={panel.mode === "minimised"}>
          <Composer
            bind:this={composers[panel.draftId]}
            {bridge}
            draft={entry.draft}
            from={entry.from}
            openWith={entry.openWith}
            {signaturePlacement}
            idPrefix="compose-{panel.draftId}"
            onsubject={(s) => onsubject(panel.draftId, s)}
            onclose={(reason) => onfinished(panel.draftId, reason)}
          />
        </div>
      </div>
    {/if}
  {/each}
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 1;
    background: var(--backdrop);
  }
  .dock {
    position: fixed;
    z-index: 31;
    right: var(--space-5);
    bottom: var(--statusbar-h);
    display: flex;
    flex-direction: row-reverse;
    align-items: flex-end;
    gap: var(--space-4);
    max-width: calc(100vw - 2 * var(--space-5));
    pointer-events: none;
  }
  .panel {
    position: relative;
    z-index: 0;
    pointer-events: auto;
    display: flex;
    flex-direction: column;
    width: 520px;
    height: min(640px, calc(100vh - var(--titlebar-h) - var(--statusbar-h) - var(--space-5)));
    background: var(--surface);
    border: 1px solid var(--line-strong);
    border-bottom: 0;
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
    box-shadow: var(--shadow-2);
    overflow: hidden;
  }
  .panel.minimised {
    width: 240px;
    height: auto;
  }
  .panel.maximised {
    position: fixed;
    z-index: 2;
    top: 50%;
    left: 50%;
    width: min(960px, calc(100vw - 2 * var(--space-5)));
    height: 80vh;
    transform: translate(-50%, -50%);
    border-bottom: 1px solid var(--line-strong);
    border-radius: var(--radius-lg);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: var(--titlebar-h);
    padding: 0 var(--space-3) 0 var(--space-5);
    background: var(--rail);
    border-bottom: 1px solid var(--line);
    color: var(--text-secondary);
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
  }
  .panel.minimised .bar {
    border-bottom: 0;
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    text-align: left;
    background: none;
    border: 0;
    padding: 0;
    color: inherit;
    font: inherit;
  }
  button.title {
    cursor: pointer;
  }
  .body {
    flex: 1;
    min-height: 0;
  }
  .body[hidden] {
    display: none;
  }
  /* Below 720 px: one sheet over the full width, the other panels as title bars above it. */
  .dock.narrow {
    left: 0;
    right: 0;
    max-width: none;
    flex-direction: column-reverse;
    align-items: stretch;
    gap: 0;
  }
  .dock.narrow .panel,
  .dock.narrow .panel.minimised {
    width: 100%;
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
  }
  .dock.narrow {
    max-height: calc(100vh - var(--titlebar-h) - var(--statusbar-h));
  }
  .dock.narrow .panel.minimised {
    flex-shrink: 0;
  }
  /* The sheet gives way to the title bars above it, and never covers the window's title bar. */
  .dock.narrow .panel:not(.minimised) {
    height: calc(85vh - var(--statusbar-h));
    min-height: 0;
    flex-shrink: 1;
  }
</style>
