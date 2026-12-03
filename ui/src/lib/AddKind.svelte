<script lang="ts">
  // Step 1 of Add account (design reference `settings-add-account-start`,
  // card p5-15): what to add, as three radio cards. Mail accounts keep the
  // sheet of `AddAccount.svelte`; the other two kinds are offered only by a
  // shell that has them.
  import Icon from "./Icon.svelte";
  import type { IconName } from "./Icon.svelte";

  export type AddKindValue = "mail" | "dav" | "subscription";

  let {
    value,
    offersDav,
    offersSubscriptions,
    onchange,
  }: {
    value: AddKindValue;
    offersDav: boolean;
    offersSubscriptions: boolean;
    onchange: (v: AddKindValue) => void;
  } = $props();

  const kinds = $derived(
    (
      [
        { value: "mail", icon: "mail", title: "Mail account", text: "Mail, and the calendars and contacts of the same server" },
        offersDav && {
          value: "dav",
          icon: "calendar",
          title: "Calendars and contacts",
          text: "CalDAV and CardDAV, for a server that keeps them apart from your mail",
        },
        offersSubscriptions && { value: "subscription", icon: "globe", title: "Calendar subscription", text: "A published calendar, read-only" },
      ] as const
    ).filter((k): k is { value: AddKindValue; icon: IconName; title: string; text: string } => Boolean(k)),
  );
  const uid = $props.id();

  function keys(e: KeyboardEvent) {
    const i = kinds.findIndex((k) => k.value === value);
    const step = e.key === "ArrowDown" || e.key === "ArrowRight" ? 1 : e.key === "ArrowUp" || e.key === "ArrowLeft" ? -1 : 0;
    if (step === 0 || i < 0) return;
    e.preventDefault();
    const next = kinds[(i + step + kinds.length) % kinds.length];
    if (next) {
      onchange(next.value);
      (e.currentTarget as HTMLElement).querySelector<HTMLElement>(`[data-kind="${next.value}"]`)?.focus();
    }
  }
</script>

{#if kinds.length > 1}
  <!-- svelte-ignore a11y_interactive_supports_focus (the checked radio is the focus stop) -->
  <div class="kinds" role="radiogroup" aria-label="What to add" tabindex="-1" onkeydown={keys} data-add-kind>
    {#each kinds as k (k.value)}
      <button
        type="button"
        role="radio"
        class="kind"
        aria-checked={value === k.value}
        tabindex={value === k.value ? 0 : -1}
        aria-describedby="{uid}-{k.value}"
        data-kind={k.value}
        onclick={() => onchange(k.value)}
      >
        <span class="ic" aria-hidden="true"><Icon name={k.icon} /></span>
        <span class="txt"><b>{k.title}</b><small id="{uid}-{k.value}">{k.text}</small></span>
        <span class="rad" aria-hidden="true"></span>
      </button>
    {/each}
  </div>
{/if}

<style>
  .kinds {
    display: grid;
    gap: var(--space-2);
  }
  .kind {
    display: flex;
    gap: var(--space-3);
    align-items: flex-start;
    width: 100%;
    min-height: 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    box-shadow: none;
    text-align: left;
    font-weight: normal;
    color: var(--text);
  }
  .kind:hover:not([aria-checked="true"]) {
    background: var(--surface-hover, var(--surface));
  }
  .kind[aria-checked="true"] {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
    background: color-mix(in srgb, var(--accent-soft) 45%, var(--surface));
  }
  .ic {
    flex: none;
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 8px;
    background: var(--surface-sunken);
    color: var(--text-secondary);
  }
  .kind[aria-checked="true"] .ic {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
  }
  .txt {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .txt b {
    font-weight: 650;
  }
  .txt small {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .rad {
    flex: none;
    margin-top: 6px;
    width: 16px;
    height: 16px;
    box-sizing: border-box;
    border-radius: var(--radius-full);
    border: 1.5px solid var(--line-strong, var(--text-tertiary));
    background: var(--surface);
  }
  .kind[aria-checked="true"] .rad {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 3px var(--surface);
    background: var(--accent);
  }
</style>
