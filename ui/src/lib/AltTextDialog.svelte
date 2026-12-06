<script lang="ts">
  /**
   * Alt text of a picture in the composer (card ux-94, D93; screen
   * `cmp-picture-alt`): a description, or "Mark as decorative" for an empty
   * `alt`. The composer writes the attribute.
   */
  import { onMount } from "svelte";

  let {
    alt,
    onsave,
    oncancel,
  }: {
    /** The picture's alt text: null when none was set, "" when decorative. */
    alt: string | null;
    onsave: (alt: string | null) => void;
    oncancel: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let text = $state(alt ?? "");
  // svelte-ignore state_referenced_locally
  let decorative = $state(alt === "");
  let area: HTMLTextAreaElement | undefined = $state();

  onMount(() => area?.focus());

  function submit(event: Event) {
    event.preventDefault();
    if (decorative) onsave("");
    else onsave(text.trim() === "" ? null : text.trim());
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="backdrop"
  role="dialog"
  aria-modal="true"
  aria-label="Alt text"
  tabindex="-1"
  onkeydown={(e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    } else if (e.key === "Enter" && !e.shiftKey && e.target === area) {
      // Return saves, as in the screen; Shift+Return is a new line.
      submit(e);
    }
  }}
>
  <form class="dialog dlg-s" onsubmit={submit}>
    <h2>Alt text</h2>
    <p class="hint">Describe the picture for people who use a screen reader or whose mail app does not show pictures.</p>
    <textarea bind:this={area} bind:value={text} aria-label="Description" rows="3" disabled={decorative}></textarea>
    <label class="check"><input type="checkbox" bind:checked={decorative} />Mark as decorative</label>
    <p class="hint indent">Screen readers skip it.</p>
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit">OK</button>
    </div>
  </form>
</div>

<style>
  .hint {
    margin: 0 0 var(--space-4);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .hint.indent {
    margin: var(--space-1) 0 0 26px;
  }
  textarea {
    width: 100%;
    box-sizing: border-box;
    min-height: 72px;
    resize: vertical;
    font: inherit;
  }
  textarea:disabled {
    opacity: 0.5;
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-4);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: var(--dlg-foot-gap);
  }
</style>
