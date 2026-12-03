<script lang="ts">
  import DateTimeField from "./DateTimeField.svelte";
  import type { AutoReplies, AutoReplyFields } from "../bridge";
  import { fromLocalInput, toLocalInput } from "./format";

  let {
    current,
    onsave,
    oncancel,
    ondismiss,
  }: {
    current: AutoReplies;
    onsave: (fields: AutoReplyFields) => Promise<void>;
    oncancel: () => void;
    ondismiss: () => void;
  } = $props();

  const WEEK_MS = 7 * 24 * 60 * 60 * 1000;

  // The dialog edits a copy; it is created when the dialog opens.
  // svelte-ignore state_referenced_locally
  let enabled = $state(current.enabled);
  // svelte-ignore state_referenced_locally
  let timed = $state(current.from !== null || current.until !== null);
  // svelte-ignore state_referenced_locally
  let start = $state(current.from === null ? "" : toLocalInput(current.from));
  // svelte-ignore state_referenced_locally
  let end = $state(current.until === null ? "" : toLocalInput(current.until));
  // svelte-ignore state_referenced_locally
  let subject = $state(current.subject);
  // svelte-ignore state_referenced_locally
  let message = $state(current.message);
  let busy = $state(false);
  let error = $state<string | null>(null);

  function timedChanged(on: boolean) {
    timed = on;
    if (on && !start && !end) {
      const now = new Date();
      now.setSeconds(0, 0);
      start = toLocalInput(now.getTime());
      end = toLocalInput(now.getTime() + WEEK_MS);
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    error = null;
    const from = timed ? fromLocalInput(start) : null;
    const until = timed ? fromLocalInput(end) : null;
    if (timed && from === null && until === null) {
      error = "Enter a start or an end time, or clear \"Send replies only during this time period\".";
      return;
    }
    if (from !== null && until !== null && until <= from) {
      error = "The end time must be after the start time.";
      return;
    }
    if (enabled && !message.trim()) {
      error = "Write the message to send before switching automatic replies on.";
      return;
    }
    busy = true;
    try {
      await onsave({ enabled, from, until, subject, message });
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      busy = false;
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") oncancel();
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="backdrop" role="dialog" aria-modal="true" aria-label="Automatic replies">
  <form class="dialog dlg-m" onsubmit={submit}>
    <h2>Automatic replies</h2>
    <p class="hint">
      The server answers people who write to you while you are away, even when NoMailer is closed.
    </p>
    {#if current.error}
      <p role="alert" class="error">
        The last change was not made: {current.error} The settings shown are the server's.
        <button type="button" class="link" onclick={ondismiss}>Dismiss</button>
      </p>
    {/if}
    {#if current.pending}
      <p class="hint">A change is waiting to be sent to the server.</p>
    {/if}
    <label class="choice">
      <input type="radio" name="on" checked={!enabled} onchange={() => (enabled = false)} />
      Do not send automatic replies
    </label>
    <label class="choice">
      <input type="radio" name="on" checked={enabled} onchange={() => (enabled = true)} />
      Send automatic replies
    </label>
    <fieldset disabled={!enabled}>
      <label class="choice">
        <input
          type="checkbox"
          checked={timed}
          onchange={(e) => timedChanged(e.currentTarget.checked)}
        />
        Send replies only during this time period
      </label>
      <div class="times">
        <label>
          Start time
          <DateTimeField bind:value={start} label="Start" disabled={!timed} />
        </label>
        <label>
          End time
          <DateTimeField bind:value={end} label="End" disabled={!timed} />
        </label>
      </div>
      <label>
        Subject (optional)
        <input bind:value={subject} placeholder="Out of office" />
      </label>
      <label>
        Message
        <textarea bind:value={message} rows="7"></textarea>
      </label>
      {#if current.hasHtml}
        <p class="hint">
          The server also holds a formatted (HTML) version of this message. Saving replaces it with
          the plain text above.
        </p>
      {/if}
    </fieldset>
    {#if error}
      <p role="alert" class="error">{error}</p>
    {/if}
    <div class="buttons">
      <button type="button" onclick={oncancel}>Cancel</button>
      <button class="primary" type="submit" disabled={busy}>{busy ? "Saving…" : "OK"}</button>
    </div>
  </form>
</div>

<style>
  .dialog {
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  h2 {
    margin: 0;
  }
  fieldset {
    border: 0;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  fieldset:disabled {
    opacity: 0.55;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    font-size: var(--text-md);
  }
  label.choice {
    flex-direction: row;
    align-items: center;
    gap: var(--space-3);
  }
  .times {
    display: flex;
    gap: var(--space-4);
  }
  .times label {
    flex: 1;
  }
  textarea {
    resize: vertical;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .error {
    margin: 0;
    font-size: var(--text-md);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-4));
  }
</style>
