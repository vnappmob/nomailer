<script lang="ts">
  import { onMount, untrack } from "svelte";
  import Icon from "./Icon.svelte";
  import { SWATCHES } from "../calendar/colours";
  import { defaultName, type EmptyKind } from "./davEmpty";

  /**
   * Create a calendar / Create an address book (card ux-80; approved screens
   * cal-dav-create, contacts-dav-empty): the account and host, which cannot
   * be changed here, a name ("Calendar" or "Contacts", focused and
   * selected), for a calendar a colour of the calendar palette, one
   * sentence, Cancel and Create. Create is off while the name is empty;
   * Enter creates, Escape cancels. `oncreate` queues the create and resolves
   * at once; a rejection (a name the core refuses) shows here.
   */
  let {
    kind,
    accountName,
    host,
    colour = "#0f766e",
    accountColour = null,
    oncreate,
    oncancel,
  }: {
    kind: EmptyKind;
    accountName: string;
    host: string;
    /** The colour chosen first: the next one the account's calendars do not use. */
    colour?: string;
    /** The account's colour for the bar before its name, a CSS value. */
    accountColour?: string | null;
    oncreate: (name: string, colour: string | null) => Promise<void>;
    oncancel: () => void;
  } = $props();

  let name = $state(untrack(() => defaultName(kind)));
  let chosen = $state(untrack(() => colour));
  let busy = $state(false);
  let failure = $state<string | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  const title = $derived(kind === "calendar" ? "Create a calendar" : "Create an address book");

  onMount(() => {
    input?.focus();
    input?.select();
  });

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy || name.trim() === "") return;
    busy = true;
    failure = null;
    try {
      await oncreate(name.trim(), kind === "calendar" ? chosen : null);
    } catch (err) {
      failure = err instanceof Error ? err.message : String(err);
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={keys} onmousedown={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dialog dlg-s" role="dialog" aria-modal="true" aria-labelledby="cc-title" data-create-collection={kind}>
    <form class="frame" onsubmit={submit}>
      <div class="head">
        <h2 id="cc-title">{title}</h2>
        <p class="on" data-create-on>
          <span class="bar" style:background={accountColour ?? "var(--accent)"}></span>On <b>{accountName}</b> · {host}
        </p>
      </div>
      <div class="field">
        <label for="cc-name">Name</label>
        <input
          id="cc-name"
          bind:this={input}
          bind:value={name}
          type="text"
          maxlength="200"
          autocomplete="off"
          spellcheck="false"
          aria-describedby={failure ? "cc-error" : undefined}
        />
        {#if failure}<p id="cc-error" role="alert" class="error">{failure}</p>{/if}
      </div>
      {#if kind === "calendar"}
        <div class="field">
          <span class="lbl" id="cc-colour">Colour</span>
          <div class="swatches" role="radiogroup" aria-labelledby="cc-colour">
            {#each SWATCHES as s (s.token)}
              <button
                type="button"
                class="swatch"
                class:on={chosen === s.hex}
                style="--c: var(--cal-{s.token})"
                role="radio"
                aria-checked={chosen === s.hex}
                aria-label={s.name}
                title={s.name}
                onclick={() => (chosen = s.hex)}
              >
                {#if chosen === s.hex}<Icon name="check" size={12} />{/if}
              </button>
            {/each}
          </div>
        </div>
      {/if}
      <p class="hint">It is created on the server, so it also appears in other apps that use this account. You can rename or delete it later.</p>
      <div class="buttons">
        <button type="button" onclick={oncancel}>Cancel</button>
        <button type="submit" class="primary" disabled={busy || name.trim() === ""}>Create</button>
      </div>
    </form>
  </div>
</div>

<style>
  .frame {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  h2 {
    margin: 0;
  }
  .on {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .bar {
    width: 3px;
    height: 14px;
    border-radius: 2px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  label,
  .lbl {
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .swatches {
    display: flex;
    gap: 10px;
    margin-top: 2px;
  }
  .swatch {
    width: 22px;
    height: 22px;
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--c);
    color: #fff;
  }
  .swatch.on {
    box-shadow:
      0 0 0 2px var(--surface-raised),
      0 0 0 4px var(--text);
  }
  :global([data-theme="dark"]) .swatch {
    color: #0c1312;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
    line-height: 1.45;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-3);
    margin-top: calc(var(--dlg-foot-gap) - var(--space-3));
  }
</style>
