<script lang="ts">
  import { safeImageSrc } from "./safeImage";
  import { onDestroy, onMount, tick } from "svelte";
  import Icon from "./Icon.svelte";
  import { fileSize } from "./format";
  import { MAX_PDF_PAGES, imageType, previewKind, previewText, type PreviewKind } from "./preview";

  /**
   * The attachment viewer (card p4-22, D47): images in an `<img>`, PDF drawn
   * by PDF.js into canvases (no scripting, forms, annotations or links), text
   * in a `<pre>`. Never inserts the file into the document as markup. See
   * "Attachment preview" in docs/06-design-system.md.
   */
  let {
    name,
    contentType,
    size = null,
    load,
    onopen,
    onsave,
    onremove,
    onprev,
    onnext,
    onclose,
  }: {
    name: string;
    contentType: string;
    size?: number | null;
    /** Reads the file's bytes. */
    load: () => Promise<Uint8Array>;
    onopen?: () => void;
    onsave?: () => void;
    /** Remove the file from what it belongs to (the composer's draft, card ux-96); the owner closes the viewer. */
    onremove?: () => void;
    /** The previous or next previewable attachment, when there is one. */
    onprev?: () => void;
    onnext?: () => void;
    onclose: () => void;
  } = $props();

  const kind: PreviewKind | null = $derived(previewKind(name, contentType));
  let status = $state<"loading" | "ready" | "error">("loading");
  let error = $state<string | null>(null);
  let imageUrl = $state<string | null>(null);
  let text = $state<{ text: string; cut: boolean } | null>(null);
  let pages = $state(0);
  let shownPages = $state(0);
  let pagesBox = $state<HTMLDivElement | null>(null);
  let dialog = $state<HTMLDivElement | null>(null);
  let closeButton = $state<HTMLButtonElement | null>(null);
  let pdf: { numPages: number; getPage(n: number): Promise<unknown> } | null = null;
  let pdfTask: { destroy(): Promise<void> } | null = null;
  let observer: IntersectionObserver | null = null;
  let disposed = false;
  const returnFocus = typeof document !== "undefined" ? (document.activeElement as HTMLElement | null) : null;

  async function render() {
    status = "loading";
    error = null;
    try {
      const bytes = await load();
      if (disposed) return;
      if (kind === "image") {
        imageUrl = URL.createObjectURL(new Blob([bytes as BlobPart], { type: imageType(name, contentType) }));
      } else if (kind === "text") {
        text = previewText(bytes);
      } else if (kind === "pdf") {
        await openPdf(bytes);
      }
      status = "ready";
    } catch (e) {
      if (disposed) return;
      status = "error";
      error = e instanceof Error ? e.message : String(e);
    }
  }

  async function openPdf(bytes: Uint8Array) {
    const pdfjs = await import("pdfjs-dist");
    // The worker is bundled by Vite as a plain script of the app's origin
    // (no `blob:` and no `.mjs` file type to serve), and started once.
    if (!pdfjs.GlobalWorkerOptions.workerPort) {
      const { default: PdfWorker } = await import("pdfjs-dist/build/pdf.worker.min.mjs?worker");
      pdfjs.GlobalWorkerOptions.workerPort = new PdfWorker();
    }
    // No scripting, no XFA forms, nothing fetched: PDF.js reads only these bytes.
    const task = pdfjs.getDocument({
      data: bytes,
      enableXfa: false,
      disableAutoFetch: true,
      useWorkerFetch: false,
      stopAtErrors: false,
    });
    pdfTask = task;
    const doc = await task.promise;
    if (disposed) {
      void task.destroy();
      return;
    }
    pdf = doc as unknown as typeof pdf;
    pages = Math.min(doc.numPages, MAX_PDF_PAGES);
    shownPages = Math.min(pages, 2);
    status = "ready";
    await tick();
    // The first pages at once; the rest as they come near the view.
    for (const canvas of pagesBox?.querySelectorAll<HTMLCanvasElement>("canvas[data-page]") ?? []) {
      void drawPage(canvas, Number(canvas.dataset.page));
    }
    observePages();
  }

  /** Draws pages as they come near the view. */
  function observePages() {
    if (!pagesBox) return;
    observer?.disconnect();
    observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          const canvas = entry.target as HTMLCanvasElement;
          observer?.unobserve(canvas);
          void drawPage(canvas, Number(canvas.dataset.page));
          if (shownPages < pages) shownPages = Math.min(pages, shownPages + 2);
        }
      },
      { root: pagesBox, rootMargin: "400px" },
    );
    for (const canvas of pagesBox.querySelectorAll<HTMLCanvasElement>("canvas[data-page]")) {
      if (!canvas.dataset.drawn) observer.observe(canvas);
    }
  }

  $effect(() => {
    void shownPages;
    if (pdf) void tick().then(observePages);
  });

  async function drawPage(canvas: HTMLCanvasElement, number: number) {
    if (!pdf || canvas.dataset.drawn) return;
    canvas.dataset.drawn = "1";
    try {
      // eslint-disable-next-line @typescript-eslint/no-explicit-any -- the page proxy of PDF.js.
      const page = (await pdf.getPage(number)) as any;
      const width = pagesBox ? Math.max(200, pagesBox.clientWidth - 48) : 800;
      const base = page.getViewport({ scale: 1 });
      const scale = width / base.width;
      const ratio = window.devicePixelRatio || 1;
      const viewport = page.getViewport({ scale: scale * ratio });
      canvas.width = Math.floor(viewport.width);
      canvas.height = Math.floor(viewport.height);
      canvas.style.width = `${Math.floor(viewport.width / ratio)}px`;
      canvas.style.height = `${Math.floor(viewport.height / ratio)}px`;
      // No annotation or form layers: links and widgets in the PDF are not shown.
      await page.render({ canvas, viewport, annotationMode: 0 }).promise;
    } catch {
      canvas.dataset.failed = "1";
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    } else if (e.key === "ArrowLeft" && onprev && !(e.target instanceof HTMLInputElement)) {
      e.preventDefault();
      e.stopPropagation();
      onprev();
    } else if (e.key === "ArrowRight" && onnext && !(e.target instanceof HTMLInputElement)) {
      e.preventDefault();
      e.stopPropagation();
      onnext();
    } else if (e.key === "Tab" && dialog) {
      // Focus stays in the dialog.
      const items = [...dialog.querySelectorAll<HTMLElement>("button:not([disabled]), [tabindex='0']")];
      const first = items[0];
      const last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last?.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first?.focus();
      }
    }
  }

  onMount(() => {
    closeButton?.focus();
    void render();
  });

  onDestroy(() => {
    disposed = true;
    observer?.disconnect();
    if (imageUrl) URL.revokeObjectURL(imageUrl);
    void pdfTask?.destroy();
    returnFocus?.focus?.();
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop preview-backdrop" onkeydown={keydown} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="preview" role="dialog" aria-modal="true" aria-labelledby="preview-title" bind:this={dialog}>
    <header>
      <h2 id="preview-title" class="name" title={name}>{name}</h2>
      {#if size !== null}<span class="size">{fileSize(size)}</span>{/if}
      <span class="actions">
        {#if onprev}<button class="quiet icon-only" aria-label="Previous attachment" title="Previous attachment" onclick={onprev}><Icon name="chevronLeft" /></button>{/if}
        {#if onnext}<button class="quiet icon-only" aria-label="Next attachment" title="Next attachment" onclick={onnext}><Icon name="chevronRight" /></button>{/if}
        {#if onopen}<button class="quiet" onclick={onopen}>Open</button>{/if}
        {#if onsave}<button class="quiet" onclick={onsave}>Save…</button>{/if}
        {#if onremove}<button class="quiet" onclick={onremove}>Remove</button>{/if}
        <button class="quiet icon-only" aria-label="Close preview" title="Close" bind:this={closeButton} onclick={onclose}><Icon name="close" /></button>
      </span>
    </header>
    <!-- Focusable so the preview scrolls with the keyboard. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="content" bind:this={pagesBox} tabindex="0" role="region" aria-label="Preview of {name}">
      {#if kind === null}
        <p class="message">This file cannot be previewed. Use Open or Save.</p>
      {:else if status === "loading"}
        <p class="message" role="status">Loading the preview…</p>
      {:else if status === "error"}
        <p class="message" role="alert">The preview could not be shown: {error}</p>
      {:else if kind === "image" && imageUrl}
        <img src={safeImageSrc(imageUrl)} alt={name} />
      {:else if kind === "text" && text}
        <pre class="text">{text.text}</pre>
        {#if text.cut}<p class="message">Only the first megabyte is shown. Open the file to see the rest.</p>{/if}
      {:else if kind === "pdf"}
        {#each Array.from({ length: shownPages }, (_, i) => i + 1) as n (n)}
          <canvas class="page" data-page={n} aria-label="Page {n} of {pages}"></canvas>
        {/each}
        {#if pages >= MAX_PDF_PAGES}<p class="message">Only the first {MAX_PDF_PAGES} pages are shown.</p>{/if}
      {/if}
    </div>
  </div>
</div>

<style>
  .preview-backdrop {
    z-index: 60;
  }
  .preview {
    display: flex;
    flex-direction: column;
    width: min(64rem, 94vw);
    height: min(48rem, 90vh);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid var(--line);
  }
  .name {
    margin: 0;
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .size {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  .actions {
    margin-left: auto;
    display: flex;
    gap: var(--space-2);
  }
  .content {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-4);
    padding: var(--space-6);
    background: var(--surface-sunken);
  }
  .content:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  img {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
    background: var(--surface);
  }
  .text {
    align-self: stretch;
    margin: 0;
    padding: var(--space-4);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    color: var(--text);
  }
  .page {
    box-shadow: var(--shadow-1);
    flex: none;
  }
  /* A page not drawn yet still takes room, so the observer sees it. */
  .page:not([data-drawn]) {
    width: min(100%, 40rem);
    min-height: 12rem;
  }
  .message {
    color: var(--text-secondary);
    margin: auto;
  }
</style>
