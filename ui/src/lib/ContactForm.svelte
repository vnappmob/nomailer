<script lang="ts">
  import { safeImageSrc } from "./safeImage";
  import { onMount, tick } from "svelte";
  import type { Contact, ContactEntry, ContactInput, EntryLabel } from "../bridge";
  import Icon from "./Icon.svelte";
  import { initials } from "./format";
  import { PHOTO_ACCEPT, photoFromFile } from "./photo";

  /**
   * The contact form: edits a contact in place (D28 mockups, "Edit
   * contact"). Save and Cancel sit at the top right; Cmd/Ctrl+S saves and
   * Escape cancels, asking first when something was changed.
   */
  let {
    contact,
    initial,
    subtitle,
    error,
    saving,
    onsave,
    oncancel,
  }: {
    /** The contact being edited; `null` for a new one. */
    contact: Contact | null;
    /** Values for a new contact (for example from a message sender). */
    initial?: Partial<ContactInput>;
    /** Where the contact is stored, for the header. */
    subtitle: string;
    error: string | null;
    saving: boolean;
    onsave: (input: ContactInput) => void;
    oncancel: () => void;
  } = $props();

  const blank = (): ContactInput => ({
    given: "",
    surname: "",
    title: "",
    organization: "",
    emails: [],
    phones: [],
    addresses: [],
    birthday: null,
    notes: "",
  });
  // The form edits its own copy; a new form is made for every contact.
  // svelte-ignore state_referenced_locally
  const start: ContactInput = structuredClone($state.snapshot(contact ?? { ...blank(), ...initial }));
  let given = $state(start.given);
  let surname = $state(start.surname);
  let title = $state(start.title);
  let organization = $state(start.organization);
  let emails = $state<ContactEntry[]>(start.emails.map((e) => ({ ...e })));
  let phones = $state<ContactEntry[]>(start.phones.map((e) => ({ ...e })));
  let addresses = $state<ContactEntry[]>(start.addresses.map((e) => ({ ...e })));
  let notes = $state(start.notes);
  /** The photo as a `data:` URI (card p4-22); `photoChanged` once the user set or removed it. */
  let photo = $state<string | null>(start.photo ?? null);
  let photoChanged = $state(false);
  let photoError = $state<string | null>(null);
  let photoInput: HTMLInputElement | undefined = $state();

  async function pickPhoto(file: File | undefined) {
    if (!file) return;
    photoError = null;
    try {
      photo = await photoFromFile(file);
      photoChanged = true;
    } catch (e) {
      photoError = e instanceof Error ? e.message : String(e);
    }
  }
  let day = $state(start.birthday ? String(start.birthday.day) : "");
  let month = $state(start.birthday ? String(start.birthday.month) : "");
  let year = $state(start.birthday?.year ? String(start.birthday.year) : "");
  let birthdayError = $state<string | null>(null);
  let confirmDiscard = $state(false);
  let first: HTMLInputElement | undefined = $state();

  // Rows to type into when a list is empty.
  if (emails.length === 0) emails.push({ label: "work", value: "" });
  if (phones.length === 0) phones.push({ label: "work", value: "" });
  if (addresses.length === 0) addresses.push({ label: "work", value: "" });

  const months = Array.from({ length: 12 }, (_, i) =>
    new Date(2000, i, 1).toLocaleDateString(undefined, { month: "long" }),
  );

  /**
   * The form as an input, or the birthday's error. Reads state only, so the
   * `changed` derivation may call it (writing state there throws).
   */
  function parse(): { input: ContactInput | null; error: string | null } {
    let birthday: ContactInput["birthday"] = null;
    if (day !== "" || month !== "" || year !== "") {
      const d = Number(day);
      const m = Number(month);
      const y = year === "" ? null : Number(year);
      if (!Number.isInteger(d) || d < 1 || d > 31 || !Number.isInteger(m) || m < 1 || m > 12) {
        return { input: null, error: "Enter a day and a month for the birthday, or clear all three fields." };
      }
      if (y !== null && (!Number.isInteger(y) || y < 1 || y > 9999)) {
        return { input: null, error: "The year must be a number, or left empty." };
      }
      birthday = { day: d, month: m, year: y };
    }
    const keep = (list: ContactEntry[]) =>
      list.filter((e) => e.value.trim() !== "").map((e) => ({ key: e.key ?? null, label: e.label, value: e.value.trim() }));
    const input: ContactInput = {
      given: given.trim(),
      surname: surname.trim(),
      title: title.trim(),
      organization: organization.trim(),
      emails: keep(emails),
      phones: keep(phones),
      addresses: keep(addresses),
      birthday,
      notes: notes.trim(),
      ...(photoChanged ? { photoChanged: true, photo } : {}),
    };
    return { input, error: null };
  }

  function collect(): ContactInput | null {
    const { input, error } = parse();
    birthdayError = error;
    return input;
  }

  const changed = $derived.by(() => {
    const now = parse().input;
    if (!now) return true;
    if (photoChanged) return true;
    const before = structuredClone($state.snapshot(contact ?? { ...blank(), ...initial }));
    const strip = (list: ContactEntry[]) => list.filter((e) => e.value.trim() !== "").map((e) => [e.label, e.value.trim()]);
    return (
      JSON.stringify([now.given, now.surname, now.title, now.organization, now.notes, now.birthday, strip(now.emails), strip(now.phones), strip(now.addresses)]) !==
      JSON.stringify([before.given, before.surname, before.title, before.organization, before.notes.trim(), before.birthday, strip(before.emails), strip(before.phones), strip(before.addresses)])
    );
  });

  function save() {
    const input = collect();
    if (input && !saving) onsave(input);
  }

  let keepButton: HTMLButtonElement | undefined = $state();
  /** Where the focus was when the question came up, to return to on Keep editing. */
  let before: HTMLElement | null = null;

  async function cancel() {
    if (!changed) {
      oncancel();
      return;
    }
    if (confirmDiscard) return;
    before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    confirmDiscard = true;
    await tick();
    keepButton?.focus();
  }

  function keepEditing() {
    confirmDiscard = false;
    (before?.isConnected ? before : first)?.focus();
    before = null;
  }

  function keydown(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      save();
    } else if (e.key === "Escape") {
      e.preventDefault();
      // Escape at the question keeps editing; it never discards.
      if (confirmDiscard) keepEditing();
      else void cancel();
    }
  }

  onMount(() => first?.focus());

  const name = $derived([given, surname].filter((s) => s.trim() !== "").join(" "));
  const labels: { id: EntryLabel; text: string }[] = [
    { id: "work", text: "Work" },
    { id: "home", text: "Home" },
    { id: "mobile", text: "Mobile" },
    { id: "other", text: "Other" },
  ];
</script>

{#snippet rows(list: ContactEntry[], kind: string, placeholder: string, withMobile: boolean, multiline: boolean)}
  {#each list as e, i (i)}
    <div class="entry">
      <select bind:value={e.label} aria-label="{kind} type {i + 1}">
        {#each labels.filter((l) => withMobile || l.id !== "mobile") as l (l.id)}
          <option value={l.id}>{l.text}</option>
        {/each}
      </select>
      {#if multiline}
        <textarea rows="2" bind:value={e.value} {placeholder} aria-label="{kind} {i + 1}"></textarea>
      {:else}
        <input bind:value={e.value} {placeholder} aria-label="{kind} {i + 1}" autocomplete="off" spellcheck="false" />
      {/if}
      <button type="button" class="quiet remove" aria-label="Remove {kind.toLowerCase()} {i + 1}" onclick={() => list.splice(i, 1)}>
        <Icon name="close" size={14} />
      </button>
    </div>
  {/each}
  <button type="button" class="link add" onclick={() => list.push({ label: "work", value: "" })}>
    <Icon name="plus" size={12} /> Add {kind.toLowerCase()}
  </button>
{/snippet}

<svelte:window onkeydown={keydown} />

<section class="form" aria-label={contact ? "Edit contact" : "New contact"}>
  <header>
    <div class="photo-box">
      {#if photo}
        <img class="avatar" src={safeImageSrc(photo)} alt="" aria-hidden="true" />
      {:else}
        <span class="avatar" aria-hidden="true">{name ? initials({ name, email: "" }) : "+"}</span>
      {/if}
      <span class="photo-actions">
        <button type="button" class="link" onclick={() => photoInput?.click()}>{photo ? "Change photo" : "Add photo"}</button>
        {#if photo}
          <button
            type="button"
            class="link"
            onclick={() => {
              photo = null;
              photoChanged = true;
            }}>Remove photo</button
          >
        {/if}
      </span>
      <input
        bind:this={photoInput}
        class="hidden"
        type="file"
        accept={PHOTO_ACCEPT}
        tabindex="-1"
        aria-hidden="true"
        onchange={(e) => {
          const file = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          void pickPhoto(file);
        }}
      />
    </div>
    <div class="head">
      <h2>{contact ? "Edit contact" : "New contact"}</h2>
      <p class="muted">{subtitle}</p>
    </div>
    <div class="buttons">
      <button onclick={() => void cancel()}>Cancel</button>
      <button class="primary" disabled={saving} onclick={save}>{saving ? "Saving…" : "Save"}</button>
    </div>
  </header>

  {#if confirmDiscard}
    <div class="notice confirm" role="alertdialog" aria-label="Discard changes">
      <span>Discard your changes to this contact?</span>
      <button bind:this={keepButton} onclick={keepEditing}>Keep editing</button>
      <button class="primary danger" onclick={oncancel}>Discard</button>
    </div>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if photoError}<p class="error" role="alert">{photoError}</p>{/if}

  <div class="card">
    <div class="row">
      <span class="label" role="presentation">Name</span>
      <div class="pair">
        <input bind:this={first} bind:value={given} placeholder="First name" aria-label="First name" autocomplete="off" />
        <input bind:value={surname} placeholder="Last name" aria-label="Last name" autocomplete="off" />
      </div>
    </div>
    <div class="row">
      <span class="label" role="presentation">Work</span>
      <div class="pair">
        <input bind:value={title} placeholder="Job title" aria-label="Job title" autocomplete="off" />
        <input bind:value={organization} placeholder="Organisation" aria-label="Organisation" autocomplete="off" />
      </div>
    </div>
    <div class="row">
      <span class="label" role="presentation">Email</span>
      <div class="stack">{@render rows(emails, "Email", "name@example.com", false, false)}</div>
    </div>
    <div class="row">
      <span class="label" role="presentation">Phone</span>
      <div class="stack">{@render rows(phones, "Phone", "+1 555 0100", true, false)}</div>
    </div>
    <div class="row">
      <span class="label" role="presentation">Address</span>
      <div class="stack">{@render rows(addresses, "Address", "Street, city", false, true)}</div>
    </div>
    <div class="row">
      <span class="label" role="presentation">Birthday</span>
      <div class="stack">
        <div class="birthday">
          <input class="day" inputmode="numeric" bind:value={day} placeholder="Day" aria-label="Birthday day" />
          <select bind:value={month} aria-label="Birthday month">
            <option value="">Month</option>
            {#each months as m, i (i)}<option value={String(i + 1)}>{m}</option>{/each}
          </select>
          <input class="year" inputmode="numeric" bind:value={year} placeholder="Year (optional)" aria-label="Birthday year" />
        </div>
        {#if birthdayError}<p class="error" role="alert">{birthdayError}</p>{/if}
      </div>
    </div>
    <div class="row">
      <span class="label" role="presentation">Notes</span>
      <textarea rows="3" bind:value={notes} aria-label="Notes"></textarea>
    </div>
  </div>
  <p class="hint muted">Changes are stored on this computer at once and sent to the server through the queue, also when you are offline.</p>
</section>

<style>
  .form {
    display: grid;
    align-content: start;
    gap: var(--space-4);
    padding: var(--space-5) var(--space-6);
    overflow: auto;
    min-height: 0;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-4);
  }
  .avatar {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 52px;
    height: 52px;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  img.avatar {
    object-fit: cover;
  }
  .photo-box {
    display: grid;
    justify-items: center;
    gap: var(--space-1);
    flex-shrink: 0;
  }
  .photo-actions {
    display: flex;
    flex-direction: column;
    align-items: center;
    font-size: var(--text-xs);
  }
  .hidden {
    display: none;
  }
  .head {
    flex: 1;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: var(--text-xl);
    font-weight: var(--weight-strong);
  }
  .head p {
    margin: 0;
    font-size: var(--text-sm);
  }
  .buttons {
    display: flex;
    gap: var(--space-3);
  }
  .confirm {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
  }
  .confirm span {
    flex: 1;
  }
  .card {
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: var(--shadow-1);
    padding: var(--space-4) var(--space-5);
    display: grid;
    gap: var(--space-4);
  }
  .row {
    display: grid;
    grid-template-columns: 5.5rem minmax(0, 1fr);
    gap: var(--space-4);
    align-items: start;
  }
  .label {
    padding-top: 6px;
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
  }
  .stack {
    display: grid;
    gap: var(--space-3);
    min-width: 0;
  }
  .entry {
    display: grid;
    grid-template-columns: 6.5rem minmax(0, 1fr) auto;
    gap: var(--space-3);
    align-items: start;
  }
  .remove {
    width: var(--control-h);
    padding: 0;
  }
  .add {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    justify-self: start;
    font-size: var(--text-md);
  }
  .birthday {
    display: flex;
    gap: var(--space-3);
  }
  .day {
    width: 4.5rem;
  }
  .year {
    width: 10rem;
  }
  .row > textarea {
    width: 100%;
    resize: vertical;
  }
  textarea {
    box-sizing: border-box;
    font-family: inherit;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
  }
</style>
