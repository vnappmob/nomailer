<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { documentHeight } from "./autoHeight";
  import { onPrintDocument, printFramePrepared } from "./print";

  /**
   * The document the next print will show (card p4-20). It lives in a frame
   * with `sandbox="allow-same-origin"` and without the script permission, like the
   * message frame (D36): the core sanitized the body and our own builder
   * escaped the rest, and the document carries its own Content Security
   * Policy. On screen it is out of sight but laid out (a frame with
   * `display: none` has no layout to measure); `@media print` in `app.css`
   * hides everything else and shows this.
   */
  let html = $state<string | null>(null);
  let root: HTMLDivElement | undefined = $state();
  let frame: HTMLIFrameElement | undefined = $state();
  let stop: (() => void) | undefined;

  onMount(() => {
    // Moved out of the app's own element, so the print rules can hide the app.
    if (root) document.body.append(root);
    stop = onPrintDocument((doc) => (html = doc));
  });
  onDestroy(() => {
    stop?.();
    root?.remove();
  });

  /** The frame as tall as its document, so the content continues over the pages. */
  function loaded() {
    if (!frame) return;
    const height = documentHeight(frame.contentDocument);
    frame.style.height = `${Math.max(height, 40) + 16}px`;
    printFramePrepared();
  }
</script>

<div class="print-root" bind:this={root} aria-hidden="true">
  {#if html !== null}
    {#key html}
      <iframe
        bind:this={frame}
        title="Print document"
        sandbox="allow-same-origin"
        referrerpolicy="no-referrer"
        scrolling="no"
        srcdoc={html}
        onload={loaded}
      ></iframe>
    {/key}
  {/if}
</div>

<style>
  /* Laid out at about the width of a printed page, but out of sight. */
  .print-root {
    position: fixed;
    left: -10000px;
    top: 0;
    width: 680px;
    pointer-events: none;
  }
  iframe {
    display: block;
    width: 100%;
    border: 0;
    background: #fff;
  }
</style>
