<script lang="ts">
  import { onMount, untrack } from "svelte";
  import Icon from "./Icon.svelte";

  /**
   * A small question in the shared dialog frame (card p4-19): a confirmation
   * (Delete folder, Empty folder) or one name to type (Rename folder, Save
   * search). A confirmation of something that cannot be undone focuses
   * Cancel; a name field is focused with its text selected. Escape cancels,
   * Enter in the field confirms. `error` is shown under the field.
   */
  let {
    title,
    text = "",
    notice = null,
    warning = null,
    focusCancel = false,
    detail = null,
    field = null,
    action,
    danger = false,
    error = null,
    busy = false,
    onconfirm,
    oncancel,
  }: {
    title: string;
    text?: string;
    /** A notice in a box under the text (card p6-03: rules that file into a folder). */
    notice?: string | null;
    /** A last line in bold ("This can't be undone."). */
    warning?: string | null;
    /** Cancel has the focus although the action is not dangerous. */
    focusCancel?: boolean;
    /** Preformatted text shown under `text`, such as a message about to be sent. */
    detail?: string | null;
    /** A name to type, with its label and starting value. */
    field?: { label: string; value: string } | null;
    action: string;
    danger?: boolean;
    error?: string | null;
    busy?: boolean;
    onconfirm: (value: string) => void;
    oncancel: () => void;
  } = $props();

  let value = $state(untrack(() => field?.value ?? ""));
  let input = $state<HTMLInputElement | null>(null);
  let cancel = $state<HTMLButtonElement | null>(null);
  let confirm = $state<HTMLButtonElement | null>(null);

  onMount(() => {
    if (input) {
      input.focus();
      input.select();
    } else if (danger || focusCancel) cancel?.focus();
    else confirm?.focus();
  });

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (!busy && (field === null || value.trim() !== "")) onconfirm(value);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && oncancel()}>
  <form
    class="dialog dlg-s"
    role={danger ? "alertdialog" : "dialog"}
    aria-modal="true"
    aria-labelledby="ask-title"
    aria-describedby={text ? "ask-text" : undefined}
    onsubmit={submit}
  >
    <h2 id="ask-title">{title}</h2>
    {#if text}<p id="ask-text">{text}</p>{/if}
    {#if notice}<p class="notice" data-ask-notice><Icon name="rules" size={14} /><span>{notice}</span></p>{/if}
    {#if warning}<p class="warning"><strong>{warning}</strong></p>{/if}
    {#if detail}<pre class="detail selectable">{detail}</pre>{/if}
    {#if field}
      <label for="ask-field">{field.label}</label>
      <input id="ask-field" bind:this={input} bind:value type="text" maxlength="255" autocomplete="off" spellcheck="false" />
    {/if}
    {#if error}<p role="alert" class="error">{error}</p>{/if}
    <div class="buttons">
      <button type="button" bind:this={cancel} onclick={oncancel}>Cancel</button>
      <button
        type="submit"
        bind:this={confirm}
        class:primary={!danger}
        class:danger
        disabled={busy || (field !== null && value.trim() === "")}>{action}</button
      >
    </div>
  </form>
</div>

<style>
  .dialog {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2,
  p {
    margin: 0;
  }
  label {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .notice {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background: var(--sun-soft, var(--surface));
    border: 1px solid var(--sun-line, var(--line));
    color: var(--text);
    font-size: var(--text-sm);
    line-height: 1.45;
  }
  .notice :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .detail {
    margin: 0;
    max-height: 8rem;
    overflow: auto;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    font: inherit;
    font-size: var(--text-sm);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
  button.danger {
    background: var(--danger);
    border-color: var(--danger);
    color: var(--accent-text);
  }
</style>
