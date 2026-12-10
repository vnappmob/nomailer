<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { getBridge, type CoreBridge, type Draft } from "../bridge";
  import { loadFromGroups, type FromGroup } from "../lib/fromAccounts";
  import Composer from "../lib/Composer.svelte";
  import { draftIdFromSearch, openFromSearch, windowTitle } from "../lib/composerWindow";
  import { loadPlacement } from "../lib/signature";
  import { loadPrefs, refreshAppearance, savePref } from "../lib/prefs";
  import { zoomKey, zoomStep } from "../lib/textZoom";
  import { IS_MAC } from "../lib/shortcuts";

  /**
   * The composer in a window of its own (card p2-21): the same composer as
   * the inline one, for the draft named in the window's address. It keeps no
   * message state beyond the draft in the store. Closing the window saves the
   * draft first and keeps it; see "Composer window" in docs/06-design-system.md.
   */
  let bridge = $state<CoreBridge | null>(null);
  let draft = $state<Draft | null>(null);
  let from = $state<FromGroup[]>([]);
  let subject = $state("");
  let error = $state<string | null>(null);
  let composer: { requestClose: () => Promise<void> } | undefined = $state();
  let stopListening: (() => void) | null = null;

  const placement = loadPlacement();
  // A reply keeps the title of the message it answers, whatever the subject becomes (G5).
  const title = $derived((draft?.isReply ?? draft?.quote != null) ? windowTitle(draft!.subject, true) : windowTitle(subject));

  $effect(() => {
    document.title = title;
  });

  onMount(async () => {
    try {
      const id = draftIdFromSearch(window.location.search);
      if (id === null) throw new Error("This window was opened without a message.");
      const b = await getBridge();
      const loaded = await b.loadDraft(id);
      if (loaded.sending) throw new Error("This message is already being sent.");
      from = await loadFromGroups(b, loaded.accountId);
      subject = loaded.subject;
      bridge = b;
      draft = loaded;
      stopListening = await b.onComposerCloseRequested(() => void composer?.requestClose());
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  });

  onDestroy(() => stopListening?.());

  /** Text zoom (card p4-22): the editor follows the root variable, the quote this value. */
  let zoom = $state(loadPrefs(() => localStorage).textZoom);
  function keydown(e: KeyboardEvent) {
    const z = zoomKey(e, IS_MAC);
    if (z === null) return;
    e.preventDefault();
    zoom = zoomStep(loadPrefs(() => localStorage).textZoom, z);
    savePref(() => localStorage, "textZoom", zoom);
    refreshAppearance();
  }

  async function finished() {
    try {
      await bridge?.closeComposer();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="window">
  <header class="titlebar" data-tauri-drag-region>{title}</header>
  <main>
    {#if error}
      <p role="alert" class="error problem">{error}</p>
    {:else if bridge && draft}
      <Composer
        bind:this={composer}
        {bridge}
        {draft}
        {from}
        signaturePlacement={placement}
        {zoom}
        windowed
        escapeCloses
        openTemplates={openFromSearch(window.location.search) === "template"}
        onsubject={(s) => (subject = s)}
        onclose={() => void finished()}
      />
    {/if}
  </main>
</div>

<style>
  .window {
    display: grid;
    grid-template-rows: var(--titlebar-h) minmax(0, 1fr);
    height: 100vh;
    background: var(--surface);
  }
  .titlebar {
    display: grid;
    place-items: center;
    padding: 0 7rem;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    background: var(--rail);
    border-bottom: 1px solid var(--line);
    color: var(--text-secondary);
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
    user-select: none;
    -webkit-user-select: none;
  }
  main {
    min-height: 0;
  }
  .problem {
    margin: var(--space-6);
  }
</style>
