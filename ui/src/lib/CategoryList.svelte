<script lang="ts">
  import type { CategoryDef } from "../bridge";
  import { SWATCHES } from "../calendar/colours";
  import { categoryStyle, colourToken, nameProblem, renameProblem } from "./categories";

  /**
   * The master list of categories (card p4-23): name and colour of each, a
   * new category at the foot. Used by the "All categories…" dialog and by
   * Settings, Mail, "Categories". A rename may change only the
   * capitalization, since mail keeps the lower-case name (D43). Saves each
   * change through `onsave`; a refusal is shown under the list.
   */
  let {
    list,
    onsave,
  }: {
    list: CategoryDef[];
    onsave: (list: CategoryDef[]) => Promise<void>;
  } = $props();

  let adding = $state("");
  let error = $state<string | null>(null);
  let busy = $state(false);

  async function save(next: CategoryDef[]) {
    busy = true;
    error = null;
    try {
      await onsave(next);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  function add() {
    const name = adding.trim();
    const problem = nameProblem(name, list);
    if (problem) {
      error = problem;
      return;
    }
    adding = "";
    void save([...list, { name, colour: colourToken(name) }]);
  }

  function rename(c: CategoryDef, to: string) {
    const name = to.trim();
    if (name === c.name) return;
    const problem = renameProblem(c.name, name) ?? nameProblem(name, list, c.name);
    if (problem) {
      error = problem;
      return;
    }
    void save(list.map((o) => (o === c ? { ...o, name } : o)));
  }

  function recolour(c: CategoryDef, colour: number) {
    void save(list.map((o) => (o === c ? { ...o, colour } : o)));
  }

  function remove(c: CategoryDef) {
    void save(list.filter((o) => o !== c));
  }
</script>

<div class="categories">
  {#if list.length === 0}
    <p class="muted">No categories yet. Categories found on messages show with a colour of their own.</p>
  {/if}
  <ul aria-label="Categories">
    {#each list as c (c.name.toLowerCase())}
      <li>
        <span class="dot" style={categoryStyle(c.colour)} aria-hidden="true"></span>
        <input
          aria-label="Name of {c.name}"
          value={c.name}
          disabled={busy}
          onchange={(e) => rename(c, e.currentTarget.value)}
        />
        <select aria-label="Colour of {c.name}" value={c.colour} disabled={busy} onchange={(e) => recolour(c, Number(e.currentTarget.value))}>
          {#each SWATCHES as s (s.token)}<option value={s.token}>{s.name}</option>{/each}
        </select>
        <button class="quiet" disabled={busy} aria-label="Delete {c.name}" onclick={() => remove(c)}>Delete</button>
      </li>
    {/each}
  </ul>
  <form
    class="add"
    onsubmit={(e) => {
      e.preventDefault();
      add();
    }}
  >
    <input aria-label="New category" placeholder="New category" bind:value={adding} disabled={busy} />
    <button type="submit" disabled={busy || adding.trim() === ""}>Add</button>
  </form>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="muted note">Only the capitalization of a name can be changed: messages keep the name they were given.</p>
</div>

<style>
  ul {
    margin: 0 0 var(--space-3);
    padding: 0;
    list-style: none;
  }
  li,
  .add {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-bottom: var(--space-2);
  }
  li input,
  .add input {
    flex: 1;
    min-width: 0;
  }
  .dot {
    width: 10px;
    height: 10px;
    flex-shrink: 0;
    border-radius: var(--radius-full);
    background: var(--c);
  }
  .muted {
    margin: 0 0 var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  .note {
    font-size: var(--text-sm);
  }
  .error {
    margin: 0 0 var(--space-3);
    color: var(--danger);
    font-size: var(--text-md);
  }
</style>
