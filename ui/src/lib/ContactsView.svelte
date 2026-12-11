<script lang="ts" module>
  /** Something another part of the app asks the Contacts module to show. */
  export type ContactsTarget =
    | { kind: "open"; accountId: number; contactId: number }
    | { kind: "add"; accountId: number; name: string | null; email: string }
    /** New contact from the New menu or ⌘N (card ux-120): the open book when it can be changed, else the default account's. */
    | { kind: "new" }
    /** New contact group from the New menu (card ux-120): the open book. */
    | { kind: "newGroup" }
    /** An account icon on the rail (card ux-38): scroll to the account and select its address book. */
    | { kind: "account"; accountId: number };
</script>

<script lang="ts">
  import { safeImageSrc } from "./safeImage";
  import { onMount, tick } from "svelte";
  import type {
    Account,
    AddressBook,
    Contact,
    ContactInput,
    ContactRow,
    CoreBridge,
    DavSyncState,
    EmailRow,
    EntryLabel,
    EventHit,
  } from "../bridge";
  import CommandBar, { type Command, type SplitMenu } from "./CommandBar.svelte";
  import type { NewAvailability } from "./newMenu";
  import { overflowItems } from "./commandFit";
  import ContactForm from "./ContactForm.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import { contactMenu } from "./contextMenus";
  import ShareDialog from "./ShareDialog.svelte";
  import DirectoryPane from "./DirectoryPane.svelte";
  import { isLinked, shareMenuLabel } from "./sharing";
  import { groupHead, syncLine, withPairs } from "./dav";
  import { accountColour, accountColourStyle, groupByOffer } from "./accounts";
  import EmptyState from "./EmptyState.svelte";
  import Icon from "./Icon.svelte";
  import { eventWhen, initials, shortDate } from "./format";
  import { indexLetter, loadContactSort, sortContacts, sortKey } from "./contactPrefs";

  import { exportedText } from "./filesInOut";
  import AccountTitle from "./AccountTitle.svelte";
  import { IS_MAC, shortcutLabel } from "./shortcuts";
  import DavEmptyBlock from "./DavEmptyBlock.svelte";
  import CreateCollectionDialog from "./CreateCollectionDialog.svelte";
  import { blockLabel, creatingText, emptyBlock, type EmptyAction } from "./davEmpty";
  import PaneInfo from "./PaneInfo.svelte";
  import { paneNotes } from "./paneNotes";
  import type { RefusedCreate } from "../bridge";
  import FailedChanges from "./FailedChanges.svelte";
  import RefusedNotice from "./RefusedNotice.svelte";
  import { moduleOf } from "./refusedPim";
  import { refusedPim } from "./refusedStore.svelte";
  import type { RefusedPimChange } from "../bridge/types";
  let {
    bridge,
    accounts,
    accountId,
    version,
    target,
    ontargetused,
    oncompose,
    onopenmail,
    onopenevent,
    prefsVersion = 0,
    onnotice,
    onsync,
    syncing = false,
    onaccountserver,
    onaccountpassword,
    onreportproblem,
    newMenu,
  }: {
    /** The menu of the arrow on New contact (card ux-120); `own` says whether the open book takes a new group. */
    newMenu?: (own: Partial<NewAvailability>) => SplitMenu;
    bridge: CoreBridge;
    accounts: Account[];
    /** The account selected in Mail; Contacts opens on it. */
    accountId: number | null;
    /** Bumped after every sync, so the lists are read again. */
    version: number;
    target: ContactsTarget | null;
    ontargetused: () => void;
    /** Opens a new message to these addresses ("Name <address>, ..."). */
    oncompose: (accountId: number, to: string) => void;
    /** Opens a message of "Recent mail" in Mail. */
    onopenmail: (accountId: number, row: EmailRow) => void;
    /** Opens an event of "Upcoming events" in Calendar. */
    onopenevent: (hit: EventHit) => void;
    /** Bumped when Settings changed the sort order (the web client's dialog shares the page). */
    prefsVersion?: number;
    /** Tells the app to show a short result (an export finished). */
    onnotice?: (text: string) => void;
    /** Syncs every account now (the Sync command). */
    onsync?: () => Promise<void>;
    /** A sync is running. */
    syncing?: boolean;
    /** Opens an account's Server tab in Settings (card ux-80). */
    onaccountserver?: (accountId: number) => void;
    /** Opens the password field of an account's settings (card ux-80). */
    onaccountpassword?: (accountId: number) => void;
    /** Opens Report a problem (card ux-80). */
    onreportproblem?: (accountId: number) => void;
  } = $props();

  interface Tree {
    account: Account;
    books: AddressBook[];
    /** The account's directory offers a Directory row (card p4-21). */
    directory: boolean;
    /** Creates of address books the server refused (card ux-80). */
    refused: RefusedCreate[];
  }
  /** The block of an account without address books in the app (card ux-80), or null. */
  function blockOf(t: Tree) {
    if (t.books.length > 0) return null;
    return emptyBlock({
      kind: "contacts",
      host: t.account.host,
      state: davSync[t.account.id],
      canCreate: t.account.canCreateAddressBooks === true,
      refused: t.refused,
    });
  }
  /** The account whose Create an address book dialog is open. */
  let creatingFor = $state<Tree | null>(null);
  function emptyAction(t: Tree, action: EmptyAction) {
    const id = t.account.id;
    if (action === "create") creatingFor = t;
    else if (action === "password") onaccountpassword?.(id);
    else if (action === "server") onaccountserver?.(id);
    else if (action === "report") onreportproblem?.(id);
    else if (action === "retry") void bridge.refreshSubscription(id).catch(() => {}).then(reload);
  }
  async function createBook(t: Tree, name: string) {
    const id = await bridge.createCollection(t.account.id, "contacts", name, null);
    creatingFor = null;
    await reload();
    // The new address book is selected, to add contacts to it at once.
    if (tree.some((x) => x.books.some((b) => b.id === id))) {
      sel = { accountId: t.account.id, bookId: id, groupId: null };
      await loadRows();
    }
  }
  async function retryCreate(t: Tree, r: RefusedCreate) {
    try {
      await bridge.retryCreateCollection(t.account.id, r.operationId);
    } catch (e) {
      error = fail(e);
    }
    await reload();
  }
  /** The account whose directory is shown instead of an address book (card p4-21). */
  let dirAccount = $state<number | null>(null);
  let tree = $state<Tree[]>([]);
  /** Accounts with address books or a directory, each own account followed by its linked ones (D50); the others are named in one line. */
  const grouped = $derived.by(() => {
    const g = groupByOffer(tree.map((t) => ({ ...t, id: t.account.id, parentId: t.account.parentId })), (t) => t.books.length > 0 || t.directory || blockOf(t) !== null);
    // A paired CalDAV and CardDAV account follows its mail account (card p5-15).
    const order = withPairs(g.shown.map((t) => t.account));
    return { shown: order.map((a) => g.shown.find((t) => t.account === a)!), without: g.without };
  });
  /** What the info button at the foot of the list says (card ux-113). */
  const info = $derived(
    paneNotes("contacts", {
      empty: grouped.shown.flatMap((t) => {
        const b = blockOf(t);
        return b?.tone === "plain" && t.account.host ? [{ id: t.account.id, name: groupHead(t.account, accounts).name, host: t.account.host }] : [];
      }),
      hidden: grouped.without
        // A mail account whose paired address books are shown under its name is not named (card p5-15).
        .filter((t) => !isLinked(t.account) && !grouped.shown.some((s) => s.account.pairedWith === t.account.id))
        .map((t) => ({ id: t.account.id, name: t.account.name })),
    }),
  );
  /** The refresh of each CalDAV and CardDAV account (card p5-15). */
  let davSync = $state<Record<number, DavSyncState>>({});
  onMount(() => {
    // Opening the module refreshes CalDAV address books last refreshed more
    // than five minutes ago (D83, "Sync timing").
    void bridge.syncPimOnOpen("contacts").catch(() => {});
    void bridge
      .davSyncStates()
      .then((list) => {
        for (const st of list) davSync[st.accountId] = st;
      })
      .catch(() => {});
    let stop: (() => void) | undefined;
    void bridge
      .onDavSync((st) => {
        davSync[st.accountId] = st;
        if (!st.syncing) void reload();
      })
      .then((s) => (stop = s));
    return () => stop?.();
  });
  let booksNav = $state<HTMLElement | null>(null);
  let loaded = $state(false);
  /** The address book (and group) shown. */
  let sel = $state<{ accountId: number; bookId: number; groupId: number | null } | null>(null);
  let query = $state("");
  let rows = $state<ContactRow[]>([]);
  let selectedId = $state<number | null>(null);
  let detail = $state<Contact | null>(null);
  let mode = $state<"view" | "edit" | "new">("view");
  let newInitial = $state<Partial<ContactInput> | undefined>(undefined);
  let formError = $state<string | null>(null);
  let saving = $state(false);
  let error = $state<string | null>(null);
  let confirmDelete = $state(false);
  let renaming = $state<string | null>(null);
  let newGroup = $state<string | null>(null);
  let memberQuery = $state("");
  let memberChoices = $state<ContactRow[]>([]);
  let groupEmails = $state<Map<number, string>>(new Map());
  let menu = $state<{ x: number; y: number; items: MenuItem[]; label?: string } | null>(null);
  /** The address book in the Share dialog (cards p4-16, p4-17). */
  let shareBook = $state<{ id: number; name: string; accountId: number } | null>(null);
  let toast = $state<{ text: string; undo?: () => void } | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  const book = $derived(
    sel ? (tree.find((t) => t.account.id === sel?.accountId)?.books.find((b) => b.id === sel?.bookId) ?? null) : null,
  );
  const owner = $derived(sel ? (tree.find((t) => t.account.id === sel?.accountId)?.account ?? null) : null);
  const groups = $derived(book?.groups ?? []);
  const showingGroup = $derived(sel?.groupId != null && detail?.isGroup === true && detail.id === sel.groupId);
  // The order comes from Settings > Contacts (`localStorage` is shared by the windows).
  let sort = $state(loadContactSort(() => localStorage));
  function readSort() {
    sort = loadContactSort(() => localStorage);
  }
  $effect(() => {
    void prefsVersion;
    readSort();
  });
  onMount(() => {
    const onStorage = () => readSort();
    window.addEventListener("storage", onStorage);
    window.addEventListener("focus", onStorage);
    return () => {
      window.removeEventListener("storage", onStorage);
      window.removeEventListener("focus", onStorage);
    };
  });
  const ordered = $derived(sortContacts(rows, sort));
  const sections = $derived.by(() => {
    const out: { letter: string; rows: ContactRow[] }[] = [];
    for (const r of ordered) {
      const letter = indexLetter(sortKey(r, sort));
      const last = out[out.length - 1];
      if (last?.letter === letter) last.rows.push(r);
      else out.push({ letter, rows: [r] });
    }
    return out;
  });

  function fail(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function say(text: string, undo?: () => void) {
    clearTimeout(toastTimer);
    toast = { text, undo };
    toastTimer = setTimeout(() => (toast = null), undo ? 8000 : 4000);
  }

  async function loadTree() {
    try {
      const next: Tree[] = [];
      for (const account of accounts) {
        const books = await bridge.listAddressBooks(account.id);
        // A linked account uses its parent's directory, which is listed there.
        const dir = isLinked(account) ? null : await bridge.directoryList(account.id).catch(() => null);
        const refused = account.canCreateAddressBooks ? await bridge.listRefusedCreates(account.id).catch(() => []) : [];
        next.push({ account, books, directory: dir?.state === "listed" || dir?.state === "refused", refused });
      }
      tree = next;
      error = null;
      const stillThere = sel && next.some((t) => t.account.id === sel?.accountId && t.books.some((b) => b.id === sel?.bookId));
      if (!stillThere) {
        const pick = next.find((t) => t.account.id === accountId && t.books.length > 0) ?? next.find((t) => t.books.length > 0);
        const b = pick?.books.find((b) => b.isDefault) ?? pick?.books[0];
        sel = pick && b ? { accountId: pick.account.id, bookId: b.id, groupId: null } : null;
        detail = null;
        selectedId = null;
      } else if (sel?.groupId != null && !next.some((t) => t.books.some((b) => b.groups.some((g) => g.id === sel?.groupId)))) {
        sel = { ...sel, groupId: null };
        detail = null;
      }
    } catch (e) {
      error = fail(e);
    } finally {
      loaded = true;
    }
  }

  async function loadRows() {
    if (!sel) {
      rows = [];
      return;
    }
    const mine = sel;
    try {
      const list = await bridge.listContacts(mine.accountId, mine.bookId, query);
      if (sel === mine) rows = list;
    } catch (e) {
      error = fail(e);
    }
  }

  async function reload() {
    await loadTree();
    await loadRows();
    if (selectedId !== null && mode === "view" && !(sel?.groupId != null)) {
      try {
        detail = await bridge.getContact(selectedId);
      } catch {
        detail = null;
        selectedId = null;
      }
    }
    if (sel?.groupId != null) await openContact(sel.groupId, false);
  }

  onMount(() => void reload());
  // The lists are read again after every sync.
  $effect(() => {
    void version;
    if (loaded) void reload();
  });
  // The accounts changed (added or removed).
  $effect(() => {
    void accounts;
    if (loaded) void reload();
  });

  async function openContact(id: number, scroll = true) {
    try {
      const c = await bridge.getContact(id);
      detail = c;
      if (!c.isGroup) selectedId = id;
      mode = "view";
      confirmDelete = false;
      renaming = null;
      formError = null;
      if (c.isGroup) await loadGroupEmails(c);
      if (scroll) await tick();
    } catch (e) {
      error = fail(e);
    }
  }

  /** What the store holds about the open contact; read again when the card or a sync changes. */
  let recentMail = $state<EmailRow[]>([]);
  let upcoming = $state<EventHit[]>([]);
  let relatedSerial = 0;
  async function loadRelated(c: Contact | null) {
    const serial = ++relatedSerial;
    if (!c || c.isGroup || c.emails.length === 0) {
      recentMail = [];
      upcoming = [];
      return;
    }
    try {
      const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
      const [mail, events] = await Promise.all([
        bridge.contactRecentMail(c.id, 5),
        bridge.contactUpcomingEvents(c.id, zone, 5),
      ]);
      if (serial !== relatedSerial) return;
      recentMail = mail;
      upcoming = events;
    } catch {
      if (serial === relatedSerial) {
        recentMail = [];
        upcoming = [];
      }
    }
  }
  $effect(() => {
    void version;
    const c = detail;
    void loadRelated(c);
  });

  async function loadGroupEmails(g: Contact) {
    const map = new Map<number, string>();
    for (const m of g.members) {
      try {
        const c = await bridge.getContact(m.id);
        const email = c.emails[0]?.value;
        if (email) map.set(m.id, email);
      } catch {
        // A member that is gone is left out.
      }
    }
    groupEmails = map;
  }

  function pickBook(accountId: number, bookId: number, groupId: number | null) {
    sel = { accountId, bookId, groupId };
    dirAccount = null;
    query = "";
    mode = "view";
    confirmDelete = false;
    if (groupId === null) {
      detail = null;
      selectedId = null;
    } else {
      void openContact(groupId);
    }
    void loadRows();
  }

  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  function searched() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void loadRows(), 120);
  }

  /** Contacts changes the server refused (card ux-87), newest first. */
  const refused = $derived(refusedPim.items.filter((r) => moduleOf(r) === "contacts"));
  /** A line names its account only when more than one account has contacts. */
  function refusedAccount(id: number): string | null {
    return tree.filter((t) => t.books.length > 0).length > 1 ? (accounts.find((a) => a.id === id)?.name ?? null) : null;
  }
  function dismissRefused(r: RefusedPimChange) {
    void refusedPim.dismiss(bridge, r).catch((e: unknown) => (error = fail(e)));
  }
  /** Open: the contact (or group) in its address book, as the sender card's request does. */
  async function openRefused(r: RefusedPimChange) {
    if (r.objectId === null) return;
    const t1 = tree.find((x) => x.account.id === r.accountId);
    try {
      const c = await bridge.getContact(r.objectId);
      const b = t1?.books.find((b) => c.bookIds.includes(b.id));
      if (c.isGroup && b) {
        pickBook(r.accountId, b.id, r.objectId);
        return;
      }
      if (b) pickBook(r.accountId, b.id, null);
      await openContact(r.objectId);
    } catch (e) {
      error = fail(e);
    }
  }
  /** "Couldn't save" at the bottom of the column: the notice in view and focused. */
  async function showRefused() {
    if (sel?.groupId != null) pickBook(sel.accountId, sel.bookId, null);
    dirAccount = null;
    await tick();
    const n = document.getElementById("refused-contacts");
    n?.scrollIntoView({ block: "nearest" });
    n?.focus();
  }

  // Requests from the sender card.
  $effect(() => {
    const t = target;
    if (!t || !loaded) return;
    void (async () => {
      if (t.kind === "open") {
        const t1 = tree.find((x) => x.account.id === t.accountId);
        try {
          const c = await bridge.getContact(t.contactId);
          const b = t1?.books.find((b) => c.bookIds.includes(b.id));
          if (b) pickBook(t.accountId, b.id, null);
          await openContact(t.contactId);
        } catch (e) {
          error = fail(e);
        }
      } else if (t.kind === "account") {
        const t1 = tree.find((x) => x.account.id === t.accountId);
        const b = t1?.books.find((b) => b.isDefault) ?? t1?.books[0];
        if (b) pickBook(t.accountId, b.id, null);
        else if (t1?.directory) dirAccount = t.accountId;
        await tick();
        booksNav?.querySelector(`[data-account="${t.accountId}"]`)?.scrollIntoView({ block: "start" });
      } else if (t.kind === "new") {
        newContact();
      } else if (t.kind === "newGroup") {
        if (dirAccount === null && canWrite) newGroup = "";
      } else {
        const t1 = tree.find((x) => x.account.id === t.accountId);
        const b = t1?.books.find((b) => b.isDefault && b.mayWrite) ?? t1?.books.find((b) => b.mayWrite);
        if (b) {
          pickBook(t.accountId, b.id, null);
          startNew({ ...splitName(t.name), emails: [{ label: "work", value: t.email }] });
        } else {
          error = "This account has no address book that can be changed.";
        }
      }
      ontargetused();
    })();
  });

  function splitName(name: string | null): { given: string; surname: string } {
    const words = (name ?? "").trim().split(/\s+/).filter((w) => w !== "");
    if (words.length === 0) return { given: "", surname: "" };
    return { given: words[0] ?? "", surname: words.slice(1).join(" ") };
  }

  /**
   * New contact (card ux-120, Q3): in the open book when it can be changed,
   * otherwise in the default account's writable book (as Add to contacts),
   * else the first writable book.
   */
  function newContact() {
    if (dirAccount === null && canWrite) {
      startNew();
      return;
    }
    const writable = (t: Tree) => t.books.find((b) => b.isDefault && b.mayWrite) ?? t.books.find((b) => b.mayWrite);
    const home = tree.find((t) => t.account.isDefault && writable(t)) ?? tree.find((t) => writable(t));
    const b = home ? writable(home) : undefined;
    if (!home || !b) {
      error = "No address book can be changed.";
      return;
    }
    dirAccount = null;
    pickBook(home.account.id, b.id, null);
    startNew();
  }

  function startNew(initial?: Partial<ContactInput>) {
    newInitial = initial;
    formError = null;
    mode = "new";
    if (sel?.groupId != null) sel = { ...sel, groupId: null };
  }

  async function save(input: ContactInput) {
    if (!sel) return;
    saving = true;
    formError = null;
    try {
      if (mode === "new") {
        const id = await bridge.createContact(sel.accountId, sel.bookId, input);
        await loadTree();
        await loadRows();
        await openContact(id);
        say("Contact saved. It is sent to the server in the background.");
      } else if (detail) {
        await bridge.updateContact(detail.id, input);
        await loadRows();
        await openContact(detail.id);
        say("Contact saved.");
      }
    } catch (e) {
      formError = fail(e);
    } finally {
      saving = false;
    }
  }

  async function remove() {
    if (!detail) return;
    const gone = detail;
    try {
      await bridge.deleteContact(gone.id);
      confirmDelete = false;
      detail = null;
      selectedId = null;
      if (sel?.groupId != null) sel = { ...sel, groupId: null };
      await loadTree();
      await loadRows();
      say(`${gone.displayName || "Contact"} deleted.`);
    } catch (e) {
      error = fail(e);
    }
  }

  async function addGroup() {
    const name = (newGroup ?? "").trim();
    if (!sel || name === "") {
      newGroup = null;
      return;
    }
    try {
      const id = await bridge.createGroup(sel.accountId, sel.bookId, name);
      newGroup = null;
      await loadTree();
      pickBook(sel.accountId, sel.bookId, id);
    } catch (e) {
      error = fail(e);
    }
  }

  async function renameGroup() {
    const name = (renaming ?? "").trim();
    if (!detail || name === "") {
      renaming = null;
      return;
    }
    try {
      await bridge.renameGroup(detail.id, name);
      renaming = null;
      await loadTree();
      await openContact(detail.id);
    } catch (e) {
      error = fail(e);
    }
  }

  async function setMembers(group: Contact, ids: number[], text: string, undo?: () => void) {
    try {
      await bridge.setGroupMembers(group.id, ids);
      await loadTree();
      await openContact(group.id);
      say(text, undo);
    } catch (e) {
      error = fail(e);
    }
  }

  async function removeMember(m: ContactRow) {
    const g = detail;
    if (!g) return;
    const before = g.members.map((x) => x.id);
    await setMembers(
      g,
      before.filter((id) => id !== m.id),
      `${m.name} removed from ${g.displayName}. The contact itself is kept.`,
      () => {
        toast = null;
        void setMembers(g, before, `${m.name} is back in ${g.displayName}.`);
      },
    );
  }

  async function addMember(m: ContactRow) {
    const g = detail;
    if (!g || g.members.some((x) => x.id === m.id)) return;
    memberQuery = "";
    memberChoices = [];
    await setMembers(g, [...g.members.map((x) => x.id), m.id], `${m.name} added to ${g.displayName}.`);
  }

  async function memberSearch() {
    if (!sel || memberQuery.trim() === "") {
      memberChoices = [];
      return;
    }
    try {
      const have = new Set(detail?.members.map((m) => m.id));
      memberChoices = (await bridge.listContacts(sel.accountId, sel.bookId, memberQuery)).filter((r) => !have.has(r.id)).slice(0, 6);
    } catch {
      memberChoices = [];
    }
  }

  function emailTo(c: Contact) {
    if (!sel) return;
    const addrs = c.isGroup
      ? c.members.flatMap((m) => {
          const e = groupEmails.get(m.id);
          return e ? [`${m.name} <${e}>`] : [];
        })
      : c.emails.slice(0, 1).map((e) => `${c.displayName && c.displayName !== e.value ? `${c.displayName.replace(/[",;<>]/g, "")} ` : ""}${c.displayName && c.displayName !== e.value ? `<${e.value}>` : e.value}`);
    if (addrs.length === 0) {
      say(c.isGroup ? "No member of this group has an email address." : "This contact has no email address.");
      return;
    }
    oncompose(sel.accountId, addrs.join(", "));
  }

  function addToGroup(anchor: HTMLElement) {
    const c = detail;
    if (!c || c.isGroup) return;
    const box = anchor.getBoundingClientRect();
    const items: MenuItem[] =
      groups.length === 0
        ? [{ label: "No groups yet: use New contact group", disabled: true, onselect: () => {} }]
        : groupChoices(c);
    menu = { x: box.left, y: box.bottom, items };
  }

  /** One item per group of the book; choosing one adds the contact to it. */
  function groupChoices(c: Contact): MenuItem[] {
    return groups.map((g) => ({
      label: g.name,
      onselect: () => {
        menu = null;
        void (async () => {
          try {
            const full = await bridge.getContact(g.id);
            const ids = full.members.map((m) => m.id);
            if (!ids.includes(c.id)) await bridge.setGroupMembers(g.id, [...ids, c.id]);
            await loadTree();
            say(`${c.displayName} added to ${g.name}.`);
          } catch (e) {
            error = fail(e);
          }
        })();
      },
    }));
  }

  /** The menu of a contact row (card ux-112): the contact opens first, so the menu acts on what the pane shows. */
  async function openRowMenu(r: ContactRow, x: number, y: number) {
    await openContact(r.id, false);
    const c = detail;
    if (!c || c.id !== r.id) return;
    const done = (work: () => void) => () => {
      menu = null;
      work();
    };
    menu = {
      x,
      y,
      label: `Actions for ${c.displayName}`,
      items: contactMenu({
        readOnly: !c.mayWrite,
        isGroup: c.isGroup,
        hasEmail: c.isGroup ? c.members.some((m) => groupEmails.has(m.id)) : c.emails.length > 0,
        canAdd: false,
        groups: groupChoices(c),
        run: {
          message: done(() => emailTo(c)),
          edit: done(() => {
            if (c.isGroup) renaming = c.displayName;
            else {
              formError = null;
              mode = "edit";
            }
          }),
          exportCard: done(() => void exportCards([c.id])),
          add: done(() => {}),
          remove: done(() => (confirmDelete = true)),
        },
      }),
    };
  }

  const canWrite = $derived(book?.mayWrite ?? false);
  /** Some address book can be changed: New contact goes there when the open one cannot (card ux-120, Q3). */
  const anyWritable = $derived(tree.some((t) => t.books.some((b) => b.mayWrite)));
  const busy = $derived(mode !== "view");

  const commands = $derived.by(() => {
    const c = detail;
    const primary: Command = {
      id: "new-contact",
      label: "New contact",
      icon: "plus",
      title: `New contact (${shortcutLabel("new", IS_MAC)})`,
      disabled: !anyWritable || busy,
      run: () => newContact(),
      menu: newMenu?.({ group: dirAccount === null && canWrite }),
    };
    const hasOne = c !== null && !busy;
    const groups1: Command[] = [
      { id: "email", label: c?.isGroup ? "Email group" : "Email", icon: "mail", title: "Write a message to this contact", disabled: !hasOne, run: () => c && emailTo(c) },
      {
        id: "edit",
        label: "Edit",
        icon: "compose",
        title: c?.isGroup ? "Rename this group" : "Edit this contact",
        disabled: !hasOne || !c?.mayWrite,
        run: () => {
          if (!c) return;
          if (c.isGroup) renaming = c.displayName;
          else {
            formError = null;
            mode = "edit";
          }
        },
      },
      { id: "delete", label: "Delete", icon: "trash", title: "Delete", danger: true, disabled: !hasOne || !c?.mayWrite, run: () => (confirmDelete = true) },
    ];
    const groups2: Command[] = [
      { id: "add-to-group", label: "Add to group", icon: "contacts", title: "Add this contact to a group", disabled: !hasOne || c?.isGroup === true || !canWrite, run: addToGroup },
    ];
    const trailing: Command[] = [
      {
        id: "export-book",
        label: "Export",
        icon: "import",
        title: "Save the contacts of this address book as a .vcf file",
        disabled: busy || sel === null,
        run: () => void exportCards(null),
      },
      {
        id: "export-card",
        label: "Export card",
        icon: "import",
        title: "Save this contact as a .vcf file",
        disabled: !hasOne || c?.isGroup === true,
        run: () => c && void exportCards([c.id]),
      },
      // Nothing of its own: it appears when commands no longer fit the bar and lists them (card ux-67).
      {
        id: "more",
        label: "More",
        icon: "more",
        title: "More commands",
        overflowOnly: true,
        run: (anchor, hidden) => {
          const box = anchor.getBoundingClientRect();
          menu = { x: box.left, y: box.bottom, items: overflowItems(hidden ?? [], anchor, () => (menu = null)), label: "More commands" };
        },
      },
    ];
    const sync: Command = {
      id: "sync",
      label: syncing ? "Syncing…" : "Sync",
      icon: "sync",
      hint: shortcutLabel("sync", IS_MAC),
      title: syncing ? "Syncing every account… Press Esc to stop" : `Sync (${shortcutLabel("sync", IS_MAC)}): check every account now`,
      pressed: syncing,
      busy: syncing,
      run: () => void onsync?.(),
    };
    return { primary, sync, groups: [groups1, groups2], trailing };
  });

  /** Saves the shown address book, or only the cards in `ids`, as a vCard file (card p4-20). */
  async function exportCards(ids: number[] | null) {
    if (!sel) return;
    error = null;
    try {
      const file = await bridge.exportContacts(sel.accountId, sel.bookId, ids);
      if (file) onnotice?.(exportedText("contacts", file));
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  function listKey(e: KeyboardEvent) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const i = ordered.findIndex((r) => r.id === selectedId);
    const next = ordered[Math.max(0, Math.min(ordered.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))];
    if (next) {
      void openContact(next.id).then(() => document.getElementById(`contact-${next.id}`)?.focus());
    }
  }

  const present = $derived(sections.map((s) => s.letter));
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ#".split("");
  function jump(letter: string) {
    document.getElementById(`letter-${letter}`)?.scrollIntoView({ block: "start" });
  }

  const LABELS: Record<EntryLabel, string> = { work: "Work", home: "Home", mobile: "Mobile", other: "Other" };
  const MONTHS = Array.from({ length: 12 }, (_, i) => new Date(2000, i, 1).toLocaleDateString(undefined, { month: "long" }));

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      say("Copied.");
    } catch {
      say("The clipboard is not available.");
    }
  }

  const subtitleOf = (c: Contact) => [c.title, c.organization].filter((s) => s !== "").join(" · ");
</script>

{#if loaded && !tree.some((t) => t.books.length > 0 || t.directory || blockOf(t) !== null)}
  <div class="all-empty">
    <EmptyState
      icon="contacts"
      title={accounts.length === 0 ? "No account yet" : "No address books yet"}
      text={accounts.length === 0
        ? "Add an account to see its address books here."
        : "The servers of your accounts don't offer contacts, or they have not synced yet. Address books appear here from any account whose server has them."}
    />
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </div>
{:else}
  <CommandBar label="Contact commands" primary={commands.primary} sync={commands.sync} groups={commands.groups} trailing={commands.trailing} />
  <div class="shell">
    <nav class="books" aria-label="Address books" aria-describedby={info.notes.length > 0 ? "ct-info-desc" : undefined} bind:this={booksNav}>
      {#each grouped.shown as t (t.account.id)}
        {@const head = groupHead(t.account, accounts)}
        {@const block = blockOf(t)}
        {@const line = block ? null : syncLine(davSync[t.account.id], t.account.dav ? t.account.host : null, "contacts")}
        <div
          class="account"
          class:linked={isLinked(t.account)}
          class:coloured={accountColour(accounts, head.id) !== null}
          style={accountColourStyle(accounts, head.id)}
          data-account={t.account.id}
        >
          <AccountTitle name={head.name} address={head.username} />
          {#if isLinked(t.account)}<span class="shared-pill">Shared</span>{/if}
        </div>
        {#if line}<p class="dav-st" class:err={line.error} data-dav-sync={t.account.id}>{line.text}</p>{/if}
        {#if block && t.account.host}
          <DavEmptyBlock
            {block}
            accountId={t.account.id}
            label={blockLabel(head.name, "contacts", t.account.host)}
            onaction={(a) => emptyAction(t, a)}
            onretry={(r) => void retryCreate(t, r)}
          />
        {/if}
        {#each t.books as b (b.id)}
          <button
            class="nav"
            class:active={dirAccount === null && sel?.bookId === b.id && sel?.groupId === null}
            onclick={() => pickBook(t.account.id, b.id, null)}
            oncontextmenu={(e) => {
              if (!b.canShare) return;
              e.preventDefault();
              menu = {
                x: e.clientX,
                y: e.clientY,
                items: [{ label: shareMenuLabel("addressBook"), onselect: () => { menu = null; shareBook = { id: b.id, name: b.name, accountId: t.account.id }; } }],
              };
            }}
          >
            <Icon name="contacts" /><span class="nav-name">{b.name}</span
            >{#if !b.mayWrite}<span class="lock" title="Read only" aria-label="Read only"><Icon name="lock" size={12} /></span>{/if}{#if b.creating && !b.waiting}<span
                class="creating"
                data-creating={b.id}>{creatingText(b, t.account.host)}</span
              >{/if}{#if b.waiting}<span class="creating" data-waiting={b.id} title={creatingText(b, t.account.host)}>Waiting</span>{/if}<span class="count">{b.contacts}</span>
          </button>
          {#if sel?.bookId === b.id}
            <div class="section-label">Contact groups</div>
            {#each b.groups as g (g.id)}
              <button class="nav sub" class:active={sel?.groupId === g.id} onclick={() => pickBook(t.account.id, b.id, g.id)}>
                <Icon name="contacts" /><span class="nav-name">{g.name}</span><span class="count">{g.members}</span>
              </button>
            {/each}
            {#if newGroup !== null}
              <!-- svelte-ignore a11y_autofocus -->
              <input
                class="new-group"
                autofocus
                bind:value={newGroup}
                placeholder="Group name"
                aria-label="Group name"
                onkeydown={(e) => {
                  if (e.key === "Enter") void addGroup();
                  if (e.key === "Escape") newGroup = null;
                }}
                onblur={() => void addGroup()}
              />
            {:else if b.mayWrite}
              <button class="link new-group-btn" onclick={() => (newGroup = "")}><Icon name="plus" size={12} /> New contact group</button>
            {/if}
          {/if}
        {/each}
        {#if t.directory}
          <button
            class="nav"
            class:active={dirAccount === t.account.id}
            onclick={() => {
              // Contact commands must not act on a card that is no longer shown.
              dirAccount = t.account.id;
              detail = null;
              selectedId = null;
              mode = "view";
            }}
          >
            <Icon name="user" /><span class="nav-name">Directory</span>
          </button>
        {/if}
      {/each}
      <div class="couldnt"><FailedChanges count={refused.length} onshow={() => void showRefused()} /></div>
      {#if info.notes.length > 0}
        <PaneInfo id="ct-info" label={info.label} notes={info.notes} accent={info.accent} onsettings={onaccountserver} bleed="var(--space-3)" />
      {/if}
    </nav>

    {#if dirAccount !== null}
      <DirectoryPane {bridge} accountId={dirAccount} {oncompose} />
    {:else if showingGroup && detail}
      <section class="group" aria-label="Contact group {detail.displayName}">
        <header>
          <span class="big-avatar" aria-hidden="true"><Icon name="contacts" size={26} /></span>
          <div class="who">
            {#if renaming !== null}
              <!-- svelte-ignore a11y_autofocus -->
              <input
                class="rename"
                autofocus
                bind:value={renaming}
                aria-label="Group name"
                onkeydown={(e) => {
                  if (e.key === "Enter") void renameGroup();
                  if (e.key === "Escape") renaming = null;
                }}
                onblur={() => void renameGroup()}
              />
            {:else}
              <h2>{detail.displayName}</h2>
            {/if}
            <p class="muted">Contact group · {[owner?.name, book?.name].filter(Boolean).join(" · ")} · {detail.members.length} {detail.members.length === 1 ? "member" : "members"}</p>
          </div>
          <button class="primary" onclick={() => emailTo(detail!)}><Icon name="mail" /> Email the group</button>
        </header>
        {#if confirmDelete}
          <div class="notice confirm" role="alertdialog" aria-label="Delete group">
            <span>Delete the group {detail.displayName}? Its members stay in your contacts.</span>
            <button onclick={() => (confirmDelete = false)}>Cancel</button>
            <button class="primary danger" onclick={remove}>Delete group</button>
          </div>
        {/if}
        <div class="card">
          <h3>Members <span class="count">{detail.members.length}</span></h3>
          {#if detail.mayWrite}
            <div class="adder">
              <input
                bind:value={memberQuery}
                oninput={() => void memberSearch()}
                placeholder="Add a member by name or address"
                aria-label="Add a member"
                autocomplete="off"
                onkeydown={(e) => {
                  if (e.key === "Enter" && memberChoices[0]) void addMember(memberChoices[0]);
                  if (e.key === "Escape") {
                    memberQuery = "";
                    memberChoices = [];
                  }
                }}
              />
              {#if memberChoices.length > 0}
                <ul class="choices" role="listbox" aria-label="Contacts to add">
                  {#each memberChoices as m, i (m.id)}
                    <li role="option" aria-selected={i === 0}>
                      <button class:first={i === 0} onclick={() => void addMember(m)}
                        ><span class="n">{m.name}</span><span class="s">{m.subtitle}</span></button
                      >
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/if}
          {#if detail.members.length === 0}
            <p class="muted pad">No members yet.</p>
          {:else}
            <ul class="members">
              {#each detail.members as m (m.id)}
                <li>
                  <button class="member" onclick={() => { pickBook(sel!.accountId, sel!.bookId, null); void openContact(m.id); }}>
                    <span class="avatar" aria-hidden="true">{initials({ name: m.name, email: "" })}</span>
                    <span class="n">{m.name}</span>
                    <span class="s">{groupEmails.get(m.id) ?? m.subtitle}</span>
                  </button>
                  {#if detail.mayWrite}
                    <button class="quiet x" aria-label="Remove {m.name} from the group" title="Remove from group" onclick={() => void removeMember(m)}><Icon name="close" size={14} /></button>
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
        </div>
        <p class="muted hint">The group puts every member in To; expand it in the message to remove someone.</p>
      </section>
    {:else}
      <section class="list" aria-label="Contacts">
        <header>
          <h2>{book?.name ?? "Contacts"} <span class="muted">{owner?.name ?? ""}{book ? `${owner ? " · " : ""}${book.contacts}` : ""}</span></h2>
        </header>
        <div class="filter">
          <Icon name="search" />
          <input
            type="search"
            bind:value={query}
            oninput={searched}
            placeholder="Filter contacts"
            aria-label="Filter contacts"
            autocomplete="off"
          />
        </div>
        <RefusedNotice
          items={refused}
          module="contacts"
          narrow
          accountName={refusedAccount}
          onopen={(r) => void openRefused(r)}
          ondismiss={dismissRefused}
          ondismissall={() => void refusedPim.dismissAll(bridge, refused).catch((e: unknown) => (error = fail(e)))}
        />
        <div class="body">
        <div class="scroller">
          {#if rows.length === 0}
            <p class="muted pad">{query.trim() !== "" ? "No contact matches this filter." : "No contacts in this address book yet."}</p>
          {:else}
            <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
            <ul class="people" aria-label="Contact list" onkeydown={listKey}>
              {#each sections as s (s.letter)}
                <li class="letter" id="letter-{s.letter}" role="presentation">{s.letter}</li>
                {#each s.rows as r (r.id)}
                  <li>
                    <button id="contact-{r.id}" class="person" class:active={r.id === selectedId} aria-current={r.id === selectedId ? "true" : undefined} onclick={() => void openContact(r.id)} oncontextmenu={(e) => { e.preventDefault(); void openRowMenu(r, e.clientX, e.clientY); }} onkeydown={(e) => { if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) { e.preventDefault(); const b = e.currentTarget.getBoundingClientRect(); void openRowMenu(r, b.left, b.bottom); } }}>
                      <span class="n">{r.name}</span>
                      {#if r.subtitle}<span class="s">{r.subtitle}</span>{/if}
                    </button>
                  </li>
                {/each}
              {/each}
            </ul>
          {/if}
        </div>
        {#if rows.length > 0 && query.trim() === ""}
          <div class="index" aria-label="Jump to letter">
            {#each alphabet as l (l)}
              <button class="quiet" class:has={present.includes(l)} disabled={!present.includes(l)} tabindex="-1" aria-label="Jump to {l}" onclick={() => jump(l)}>{l}</button>
            {/each}
          </div>
        {/if}
        </div>
      </section>

      <section class="detail selectable" aria-label="Contact details">
        {#if mode === "new" || (mode === "edit" && detail)}
          {#key mode === "new" ? "new" : detail?.id}
            <ContactForm
              contact={mode === "edit" ? detail : null}
              initial={newInitial}
              subtitle="{book?.name ?? ''}{owner ? ` · changes save to ${owner.username}` : ''}"
              error={formError}
              {saving}
              onsave={(i) => void save(i)}
              oncancel={() => (mode = "view")}
            />
          {/key}
        {:else if detail}
          <header>
            {#if detail.photo}
              <img class="big-avatar photo" src={safeImageSrc(detail.photo)} alt="" aria-hidden="true" />
            {:else}
              <span class="big-avatar" aria-hidden="true">{initials({ name: detail.displayName, email: detail.emails[0]?.value ?? "" })}</span>
            {/if}
            <div class="who">
              <h2>{detail.displayName || "(no name)"}</h2>
              {#if subtitleOf(detail)}<p>{subtitleOf(detail)}</p>{/if}
              <p class="muted">{[owner?.name, book?.name].filter(Boolean).join(" · ")}</p>
            </div>
          </header>
          <div class="actions">
            <button onclick={() => emailTo(detail!)} disabled={detail.emails.length === 0}><Icon name="mail" /> Email</button>
            <button onclick={() => { formError = null; mode = "edit"; }} disabled={!detail.mayWrite}><Icon name="compose" /> Edit</button>
          </div>
          {#if confirmDelete}
            <div class="notice confirm" role="alertdialog" aria-label="Delete contact">
              <span>Delete {detail.displayName || "this contact"}? It is also removed from the server.</span>
              <button onclick={() => (confirmDelete = false)}>Cancel</button>
              <button class="primary danger" onclick={remove}>Delete</button>
            </div>
          {/if}
          {#if detail.pending}
            <p class="notice pending" role="status">Waiting to be saved to the server.</p>
          {/if}
          <div class="card">
            <h3>Contact information</h3>
            {#each detail.emails as e (e.key ?? e.value)}
              <div class="info"><span class="k">Email</span><span class="v"><button class="link" onclick={() => oncompose(sel!.accountId, e.value)}>{e.value}</button><button class="quiet copy" aria-label="Copy {e.value}" onclick={() => void copy(e.value)}>Copy</button></span><span class="t">{LABELS[e.label]}</span></div>
            {/each}
            {#each detail.phones as p (p.key ?? p.value)}
              <div class="info"><span class="k">Phone</span><span class="v">{p.value}</span><span class="t">{LABELS[p.label]}</span></div>
            {/each}
            {#each detail.addresses as a (a.key ?? a.value)}
              <div class="info"><span class="k">Address</span><span class="v pre">{a.value}</span><span class="t">{LABELS[a.label]}</span></div>
            {/each}
            {#if detail.birthday}
              <div class="info"><span class="k">Birthday</span><span class="v">{detail.birthday.day} {MONTHS[detail.birthday.month - 1] ?? ""}{detail.birthday.year ? ` ${detail.birthday.year}` : ""}</span></div>
            {/if}
            {#if detail.notes}
              <div class="info"><span class="k">Notes</span><span class="v pre">{detail.notes}</span></div>
            {/if}
            {#if detail.emails.length + detail.phones.length + detail.addresses.length === 0 && !detail.birthday && !detail.notes}
              <p class="muted pad">Nothing else is stored for this contact. Choose Edit to add details.</p>
            {/if}
          </div>
          {#if detail.emails.length > 0}
            <div class="card related" aria-label="Recent mail">
              <h3>Recent mail</h3>
              {#if recentMail.length === 0}
                <p class="muted pad">No messages to or from {detail.displayName || "this contact"} on this computer.</p>
              {:else}
                <ul>
                  {#each recentMail as m (m.id)}
                    <li>
                      <button class="rel" onclick={() => onopenmail(detail!.accountId, m)}>
                        <Icon name="mail" size={14} />
                        <span class="n">{m.subject?.trim() || "(no subject)"}</span>
                        <time class="d">{shortDate(m.receivedAt)}</time>
                      </button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
            <div class="card related" aria-label="Upcoming events">
              <h3>Upcoming events</h3>
              {#if upcoming.length === 0}
                <p class="muted pad">No upcoming events with {detail.displayName || "this contact"}.</p>
              {:else}
                <ul>
                  {#each upcoming as ev (`${ev.eventId}-${ev.recurrenceId ?? ""}`)}
                    <li>
                      <button class="rel" onclick={() => onopenevent(ev)}>
                        <Icon name="calendar" size={14} />
                        <span class="n">{ev.title.trim() || "(no title)"}</span>
                        <time class="d">{eventWhen(ev)}</time>
                      </button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/if}
        {:else}
          <EmptyState icon="contacts" title="Select a contact" text="Choose a contact to see their details, or create a new one." />
        {/if}
      </section>
    {/if}
  </div>
{/if}

{#if error}
  <div class="toast error-toast" role="alert">{error} <button class="quiet" onclick={() => (error = null)}>Dismiss</button></div>
{/if}
{#if toast}
  <div class="toast" role="status">{toast.text}{#if toast.undo}<button class="link" onclick={toast.undo}>Undo</button>{/if}</div>
{/if}
{#if menu}
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} label={menu.label ?? "Add to group"} onclose={() => (menu = null)} />
{/if}
{#if shareBook}
  <ShareDialog
    {bridge}
    kind="addressBook"
    id={shareBook.id}
    accountId={shareBook.accountId}
    name={shareBook.name}
    onclose={() => (shareBook = null)}
  />
{/if}

{#if creatingFor && creatingFor.account.host}
  {@const t = creatingFor}
  {@const head = groupHead(t.account, accounts)}
  <CreateCollectionDialog
    kind="contacts"
    accountName={head.name}
    host={t.account.host ?? ""}
    accountColour={accountColour(accounts, head.id) !== null ? `var(--cal-${accountColour(accounts, head.id)})` : null}
    oncreate={(name) => createBook(t, name)}
    oncancel={() => (creatingFor = null)}
  />
{/if}

<style>
  .all-empty {
    flex: 1;
    min-height: 0;
  }
  .shell {
    flex: 1;
    display: grid;
    grid-template-columns: var(--folders-w) minmax(260px, 340px) minmax(0, 1fr);
    min-height: 0;
    background: var(--canvas);
  }
  .shell:has(:global(.directory-pane)) {
    grid-template-columns: var(--folders-w) minmax(0, 1fr);
  }
  .shell:has(.group) {
    grid-template-columns: var(--folders-w) minmax(0, 1fr);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  h2,
  h3 {
    margin: 0;
  }
  /* ---- Address books ---- */
  .couldnt {
    /* At the bottom of the column, as the Mail folder pane's row (card ux-87). */
    margin-top: auto;
  }
  .books {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-height: 0;
    padding: var(--space-3);
    overflow: auto;
    background: var(--pane-folders);
    border-right: 1px solid var(--line);
  }
  .account {
    display: flex;
    justify-content: space-between;
    gap: var(--space-3);
    margin-top: var(--space-3);
    padding: 0 var(--space-2);
    min-height: var(--nav-row-h);
    align-items: center;
  }
  .account :global([data-account-title]) {
    font-weight: var(--weight-strong);
  }
  /* The account colour as a 3 px bar at the header's edge, with two or more accounts (D50). */
  .account.coloured {
    position: relative;
  }
  .account.coloured::before {
    content: "";
    position: absolute;
    left: -2px;
    top: 7px;
    bottom: 7px;
    width: 3px;
    border-radius: 2px;
    background: var(--acct);
  }
  .account.linked {
    margin-left: 14px;
  }
  .nav {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    min-height: var(--nav-row-h);
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
    text-align: left;
  }
  .nav.sub {
    padding-left: var(--space-5);
  }
  .nav:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .nav.active {
    background: var(--surface-selected);
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .nav.active :global(.icon) {
    color: var(--accent);
  }
  .nav-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    min-width: 20px;
    height: 18px;
    padding: 0 6px;
    box-sizing: border-box;
    display: inline-grid;
    place-items: center;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    font-variant-numeric: tabular-nums;
  }
  .section-label {
    padding: var(--space-3) var(--space-3) var(--space-2) var(--space-5);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .new-group-btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    margin: var(--space-3) var(--space-5);
    justify-self: start;
    align-self: flex-start;
  }
  .new-group {
    margin: var(--space-2) var(--space-3);
  }
  /* ---- Contact list ---- */
  .list {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--line);
    background: var(--surface);
  }
  .list header {
    padding: var(--space-4) var(--space-5) var(--space-3);
  }
  .list h2 {
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  .list h2 .muted {
    font-size: var(--text-sm);
    font-weight: var(--weight-regular);
  }
  .filter {
    position: relative;
    margin: 0 var(--space-4) var(--space-3);
    color: var(--text-tertiary);
  }
  .filter :global(.icon) {
    position: absolute;
    top: 8px;
    left: var(--space-3);
    pointer-events: none;
  }
  .filter input {
    width: 100%;
    padding-left: 30px;
  }
  .body {
    position: relative;
    flex: 1;
    min-height: 0;
  }
  .scroller {
    height: 100%;
    overflow-y: auto;
  }
  .people {
    padding: 0 28px var(--space-3) var(--space-2);
  }
  .letter {
    padding: var(--space-3) var(--space-4) var(--space-2);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
  }
  .person {
    display: grid;
    justify-content: stretch;
    justify-items: start;
    align-items: center;
    width: 100%;
    gap: 1px;
    padding: var(--space-2) var(--space-4);
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    box-shadow: none;
    text-align: left;
  }
  .person:hover {
    background: var(--surface-hover);
  }
  .person.active {
    background: var(--surface-selected);
  }
  .person .n {
    font-weight: var(--weight-medium);
  }
  .person .s {
    overflow: hidden;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    font-weight: var(--weight-regular);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .index {
    position: absolute;
    top: var(--space-2);
    right: 2px;
    display: flex;
    flex-direction: column;
  }
  .index button {
    min-height: 0;
    width: 18px;
    height: 17px;
    padding: 0;
    font-size: 9px;
    font-weight: var(--weight-strong);
    color: var(--text-disabled);
  }
  .index button.has {
    color: var(--accent);
  }
  .pad {
    margin: 0;
    padding: var(--space-4) var(--space-5);
  }
  /* ---- Detail and group ---- */
  .detail,
  .group {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    min-height: 0;
    padding: var(--space-5) var(--space-6);
    overflow: auto;
    background: var(--canvas);
  }
  .detail:has(:global(.form)) {
    padding: 0;
  }
  .detail header,
  .group header {
    display: flex;
    align-items: center;
    gap: var(--space-4);
  }
  .big-avatar {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 64px;
    height: 64px;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-xl);
    font-weight: var(--weight-strong);
  }
  .big-avatar.photo {
    object-fit: cover;
  }
  .who {
    flex: 1;
    min-width: 0;
  }
  .who h2 {
    font-size: var(--text-2xl);
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  .who p {
    margin: 0;
  }
  .rename {
    font-size: var(--text-lg);
    width: 100%;
  }
  .actions {
    display: flex;
    gap: var(--space-3);
  }
  .actions button,
  .group header .primary {
    display: inline-flex;
    align-items: center;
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
  .pending {
    margin: 0;
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-md);
  }
  .card {
    max-width: 44rem;
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: var(--shadow-1);
  }
  .card h3 {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-5);
    border-bottom: 1px solid var(--line);
    font-size: var(--text-base);
    font-weight: var(--weight-strong);
  }
  .info {
    display: grid;
    grid-template-columns: 5.5rem minmax(0, 1fr) auto;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-5);
    border-bottom: 1px solid var(--line);
  }
  .info:last-child {
    border-bottom: 0;
  }
  .k {
    color: var(--text-tertiary);
  }
  .v {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .v.pre {
    white-space: pre-wrap;
  }
  .t {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .copy {
    min-height: 0;
    margin-left: var(--space-3);
    font-size: var(--text-xs);
  }
  .related {
    margin-top: var(--space-4);
  }
  .rel {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    min-height: 2.25rem;
    padding: var(--space-2) var(--space-5);
    border: 0;
    border-radius: 0;
    background: transparent;
    text-align: left;
  }
  .rel:hover {
    background: var(--surface-hover);
  }
  .rel .n {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rel .d {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  .adder {
    position: relative;
    padding: var(--space-3) var(--space-5);
    border-bottom: 1px solid var(--line);
  }
  .adder input {
    width: 100%;
  }
  .choices {
    position: absolute;
    top: calc(100% - var(--space-2));
    left: var(--space-5);
    right: var(--space-5);
    z-index: 5;
    padding: var(--space-2);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
  }
  .choices button {
    display: flex;
    justify-content: space-between;
    gap: var(--space-4);
    width: 100%;
    border: 0;
    background: none;
    box-shadow: none;
    text-align: left;
  }
  .choices button.first {
    background: var(--accent);
    color: var(--accent-text);
  }
  .choices .s,
  .members .s {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .choices button.first .s {
    color: var(--accent-text);
  }
  .members li {
    display: flex;
    align-items: center;
    border-bottom: 1px solid var(--line);
  }
  .members li:last-child {
    border-bottom: 0;
  }
  .member {
    flex: 1;
    display: grid;
    justify-content: stretch;
    grid-template-columns: 28px minmax(8rem, 1fr) minmax(0, 1.4fr);
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
    padding: var(--space-3) var(--space-5);
    border: 0;
    border-radius: 0;
    background: none;
    box-shadow: none;
    text-align: left;
  }
  .member .s {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .avatar {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
  }
  .x {
    width: var(--control-h);
    margin-right: var(--space-3);
    padding: 0;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
  }
  .toast {
    position: fixed;
    left: 50%;
    bottom: calc(var(--statusbar-h) + var(--space-5));
    z-index: 30;
    display: flex;
    align-items: center;
    gap: var(--space-4);
    transform: translateX(-50%);
    padding: var(--space-3) var(--space-5);
    border-radius: var(--radius-md);
    background: var(--text);
    color: var(--surface);
    box-shadow: var(--shadow-2);
    font-size: var(--text-md);
  }
  .toast .link {
    color: var(--sun);
  }
  .error-toast {
    background: var(--danger);
    color: #ffffff;
    bottom: calc(var(--statusbar-h) + 64px);
  }
  .error-toast button {
    color: #ffffff;
  }
  .shared-pill {
    margin-left: var(--space-2);
    padding: 0 var(--space-2);
    border-radius: 999px;
    background: var(--surface-sunken);
    color: var(--text-secondary);
    font-size: 11px;
  }
  .lock {
    display: inline-flex;
    margin-left: var(--space-2);
    color: var(--text-tertiary);
  }
  /* The first refresh of a CalDAV account, or its sign-in failure (card p5-15). */
  .dav-st {
    margin: 0;
    padding: 0 10px 4px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
  .dav-st.err {
    color: var(--danger);
  }
  .creating {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
</style>
