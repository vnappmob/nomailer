<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { isLinked, presetLabel, summaryText } from "../lib/sharing";
  import { reorderAt, startsRowDrag, trackRowDrag, type ReorderTarget } from "../lib/rowDrag";
  import { COLOUR_NAMES, accountColour, accountInitials, movedText, moveAccount, reordered } from "../lib/accounts";
  import SubscribeForm from "../lib/SubscribeForm.svelte";
  import { calendarOnly, hasMail, mailAccounts as withMail } from "../lib/subscriptions";
  import {
    getBridge,
    type Account,
    type AutoReplies as AutoRepliesState,
    type AutoReplyFields,
    type CoreBridge,
    type Identity,
    type NotifySettings,
    type Privacy,
    type LinkedSummary,
    type LocalMailStatus,
    type OfflineMail,
    type Quota,
    type RemoteImagesPolicy,
    type Rule,
    type Rules as RulesState,
    type SettingsPage,
    type SettingsTopic,
    type SignatureState,
    type Template,
    type TemplateInput,
    type TemplateKind,
    type TemplatesState,
    type UpdateChannel,
    type UpdateOffer,
    type UpdateProgress,
    type UpdateState,
  } from "../bridge";
  import AddAccount from "../lib/AddAccount.svelte";
  import Sheet from "../lib/Sheet.svelte";
  import ContextMenu, { type MenuItem } from "../lib/ContextMenu.svelte";
  import AutoReplies from "../lib/AutoReplies.svelte";
  import Icon, { type IconName } from "../lib/Icon.svelte";
  import ImportPst from "../lib/ImportPst.svelte";
  import ImportFile from "../lib/ImportFile.svelte";
  import ProblemReport from "../lib/ProblemReport.svelte";
  import TimeField from "../lib/TimeField.svelte";
  import Rules from "../lib/Rules.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Signatures from "../lib/Signatures.svelte";
  import TemplateEditor from "../lib/TemplateEditor.svelte";
  import { ofKind, preview } from "../lib/templates";
  import Switch from "../lib/Switch.svelte";
  import { loadPlacement } from "../lib/signature";
  import { replyModeOf, type SignatureChange } from "../lib/signatureContent";
  import { MARK_READ_CHOICES, SPELL_LANGUAGES, UNDO_SEND_CHOICES, refreshAppearance, savePref, type Prefs } from "../lib/prefs";
  import { ZOOM_STEPS, zoomLabel } from "../lib/textZoom";
  import { IS_MAC } from "../lib/shortcuts";
  import { setWeekStart } from "../calendar/dates";
  import CategoryList from "../lib/CategoryList.svelte";
  import type { CategoryDef, ConnectionSettings } from "../bridge";
  import { fileSize } from "../lib/format";
  import { messages } from "../lib/accountSettings";
  import { quotaAdvice } from "../lib/quota";
  import { LIMITS, WINDOWS, limitNotice, searchIndexText, statusLine, usagePercent, usageText } from "../lib/offlineMail";
  import { longDate } from "../lib/format";
  import {
    DEFAULT_WORK_HOURS,
    loadCalendarPrefs,
    WEEK_STARTS,
    minutesToTime,
    saveCalendarPrefs,
    timeToMinutes,
    toggleWorkDay,
    workHoursProblem,
    type CalendarPrefs,
  } from "../calendar/prefs";
  import { loadContactSort, saveContactSort, type ContactSort } from "../lib/contactPrefs";
  import { ruleSummary } from "./summary";
  import { CHANNELS, channelNote, progressText } from "./updates";
  import { searchSettings } from "./search";
  import { rovingToolbar } from "../lib/roving";
  import { accountPageTarget, passwordFailure, passwordTarget, serverTarget } from "../lib/syncStatus";
  import ChangeAccountSettings from "./ChangeAccountSettings.svelte";
  import RepairAccount from "./RepairAccount.svelte";

  /** How often the mail pages read the state of a save from the store; a local query. */
  /** The trademark notice; the site footer, the docs and the README carry the same text. */
  const TRADEMARKS =
    "Microsoft, Outlook, Exchange, Microsoft 365 and Windows are trademarks of the Microsoft group of companies. Apple, Mac and macOS are trademarks of Apple Inc., registered in the U.S. and other countries and regions. Gmail is a trademark of Google LLC. Other names are trademarks of their respective owners. nomailer is an independent project and is not affiliated with, sponsored or endorsed by any of them.";
  const POLL_MS = 3000;
  /** localStorage key: the account the mail pages show. A convenience only. */
  const ACCOUNT_KEY = "settingsAccount";

  type Page = SettingsPage | "general";

  let {
    embedded = false,
    initial = undefined,
    onclose = undefined,
    onchanged = undefined,
  }: {
    /** Shown in a dialog of the main view (the web client) instead of a window of its own. */
    embedded?: boolean;
    /** The page to show; in a dialog, a new value switches to it. */
    initial?: SettingsPage;
    /** Closes the dialog. */
    onclose?: () => void;
    /** In a dialog, a change the main view must know about (in place of `settingsChanged`). */
    onchanged?: (topic: SettingsTopic) => void;
  } = $props();

  const NAV: { group: string | null; items: { page: Page; label: string; icon: IconName }[] }[] = [
    {
      group: null,
      items: [
        { page: "accounts", label: "Accounts", icon: "user" },
        { page: "general", label: "General", icon: "sliders" },
        { page: "appearance", label: "Appearance", icon: "palette" },
      ],
    },
    {
      group: "Calendar and contacts",
      items: [
        { page: "calendar", label: "Calendar", icon: "calendar" },
        { page: "contacts", label: "Contacts", icon: "contacts" },
      ],
    },
    {
      group: "Mail",
      items: [
        { page: "signatures", label: "Signatures", icon: "signature" },
        { page: "templates", label: "Templates", icon: "template" },
        { page: "auto-replies", label: "Automatic replies", icon: "clock" },
        { page: "rules", label: "Rules", icon: "rules" },
        { page: "categories", label: "Categories", icon: "tag" },
      ],
    },
    {
      group: "More",
      items: [
        { page: "notifications", label: "Notifications", icon: "bell" },
        { page: "privacy", label: "Privacy", icon: "shield" },
        { page: "import", label: "Import data files", icon: "import" },
        { page: "diagnostics", label: "Diagnostics", icon: "pulse" },
        { page: "about", label: "About nomailer", icon: "info" },
      ],
    },
  ];
  const PAGES = new Set<string>(NAV.flatMap((g) => g.items.map((i) => i.page)));

  function pageFromHash(): Page {
    const hash = window.location.hash.slice(1);
    if (passwordTarget(hash) !== null || serverTarget(hash) !== null || accountPageTarget(hash) !== null) return hash as Page;
    return PAGES.has(hash) ? (hash as Page) : "accounts";
  }

  let bridge = $state<CoreBridge | null>(null);
  let startError = $state<string | null>(null);
  let page = $state<Page>(untrack(() => (embedded ? (initial ?? "accounts") : pageFromHash())));
  let accounts = $state<Account[]>([]);
  /** What each mail account downloads for offline use and how far it has come (card ux-36, D49). */
  let offlineMail = $state<Record<number, OfflineMail>>({});
  /** Why the last change of an account's body window or limit failed. */
  let offlineError = $state<Record<number, string>>({});
  /** The mailbox quota of each account the server reports one for (card p4-15). */
  let quotas = $state<Record<number, Quota>>({});
  /** Mail on this computer and held changes of each account (card ux-41, D51). */
  let locals = $state<Record<number, LocalMailStatus>>({});
  /** What others share with the user, by the account it comes through. */
  let shared = $state<Record<number, LinkedSummary[]>>({});
  let accountId = $state<number | null>(null);
  let error = $state<string | null>(null);
  let version = $state("");

  let prefs = $state<Prefs>(refreshAppearance());
  let notifications = $state(true);

  // ---- calendar and contacts: per installation, in localStorage ---------------
  const initialCalendar = loadCalendarPrefs(() => localStorage);
  let calendarPrefs = $state<CalendarPrefs>(initialCalendar);
  let contactSort = $state<ContactSort>(loadContactSort(() => localStorage));
  /** The work-day times as typed, so a half-typed or backwards range does not overwrite the stored hours. */
  let workStart = $state(minutesToTime(initialCalendar.workHours.start));
  let workEnd = $state(minutesToTime(initialCalendar.workHours.end));
  const workHoursError = $derived.by(() => {
    const start = timeToMinutes(workStart);
    const end = timeToMinutes(workEnd);
    if (start === null || end === null) return "Enter the start and the end of the work day as times.";
    return workHoursProblem({ ...calendarPrefs.workHours, start, end });
  });
  /** Monday first, as the calendar's week starts; `day` is `Date.getDay()`. */
  const WEEKDAYS: { day: number; short: string; long: string }[] = [
    { day: 1, short: "Mon", long: "Monday" },
    { day: 2, short: "Tue", long: "Tuesday" },
    { day: 3, short: "Wed", long: "Wednesday" },
    { day: 4, short: "Thu", long: "Thursday" },
    { day: 5, short: "Fri", long: "Friday" },
    { day: 6, short: "Sat", long: "Saturday" },
    { day: 0, short: "Sun", long: "Sunday" },
  ];

  function saveCalendar(next: CalendarPrefs) {
    calendarPrefs = next;
    saveCalendarPrefs(() => localStorage, next);
    void notifyChanged("calendar");
  }
  function setWorkTimes() {
    const start = timeToMinutes(workStart);
    const end = timeToMinutes(workEnd);
    if (start === null || end === null || workHoursProblem({ ...calendarPrefs.workHours, start, end })) return;
    saveCalendar({ ...calendarPrefs, workHours: { ...calendarPrefs.workHours, start, end } });
  }
  function toggleDay(day: number) {
    const days = toggleWorkDay(calendarPrefs.workHours.days, day);
    saveCalendar({ ...calendarPrefs, workHours: { ...calendarPrefs.workHours, days } });
  }
  function resetWorkHours() {
    workStart = minutesToTime(DEFAULT_WORK_HOURS.start);
    workEnd = minutesToTime(DEFAULT_WORK_HOURS.end);
    saveCalendar({ ...calendarPrefs, workHours: { ...DEFAULT_WORK_HOURS, days: [...DEFAULT_WORK_HOURS.days] } });
  }
  function setContactSort(sort: ContactSort) {
    contactSort = sort;
    saveContactSort(() => localStorage, sort);
    void notifyChanged("contacts");
  }
  /** The old "new messages only" setting, for identities whose reply choice was never saved. */
  const legacyNewOnly = loadPlacement() === "new";

  function signatureSummary(identity: Identity): string {
    const own = identity.htmlSignature.trim() === "" ? "No signature" : "Signature set";
    const reply = { same: "same for replies", none: "none for replies", own: "own signature for replies" }[
      replyModeOf(identity, legacyNewOnly)
    ];
    return `${own}; ${reply}`;
  }

  let query = $state("");
  const hits = $derived(searchSettings(query));
  let privacy = $state<Privacy>({ remoteImages: "ask", allowedSenders: [], allowedDomains: [] });
  let notify = $state<NotifySettings>({ dockBadge: true, accounts: [] });
  /** The name typed in the details sheet of an account. */
  let nameDraft = $state("");
  /** The account whose details sheet is open (card ux-64). */
  let detailsFor = $state<number | null>(null);
  const detailsAccount = $derived(detailsFor === null ? undefined : accounts.find((x) => x.id === detailsFor));
  type DetailsTab = "general" | "server" | "offline" | "sharing" | "subscription";
  /** The tab of the details sheet that is showing. */
  let detailsTab = $state<DetailsTab>("general");
  /** What the Server tab says of the account: the type and host, found by reading its settings. */
  let serverLine = $state<{ id: number; text: string; note: string | null } | null>(null);
  /** The tabs that apply to an account: a subscription has no server, offline mail or sharing. */
  function detailsTabs(a: Account): { id: DetailsTab; label: string }[] {
    if (!hasMail(a)) return [{ id: "general", label: "General" }, { id: "subscription", label: "Subscription" }];
    const tabs: { id: DetailsTab; label: string }[] = [{ id: "general", label: "General" }, { id: "server", label: "Server" }];
    const o = offlineMail[a.id];
    if (o && o.kind !== "downloads") tabs.push({ id: "offline", label: "Offline mail" });
    if (shared[a.id]) tabs.push({ id: "sharing", label: "Sharing" });
    return tabs;
  }
  /** Left and Right (and Home and End) move between the tabs and select the one they reach. */
  function tabKey(e: KeyboardEvent, tabs: { id: DetailsTab }[]) {
    const i = tabs.findIndex((t) => t.id === detailsTab);
    let next = -1;
    if (e.key === "ArrowRight") next = (i + 1) % tabs.length;
    else if (e.key === "ArrowLeft") next = (i - 1 + tabs.length) % tabs.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = tabs.length - 1;
    const target = tabs[next];
    if (!target) return;
    e.preventDefault();
    detailsTab = target.id;
    void focusAfter(`[data-details-tab="${target.id}"]`);
  }
  $effect(() => {
    const a = detailsAccount;
    if (!a || !bridge || !hasMail(a)) return;
    const id = a.id;
    bridge
      .accountSettings(id)
      .then(({ settings: c }) => {
        const label = c.kind === "jmap" ? "JMAP" : c.kind === "imap" ? "IMAP" : "POP3";
        let host = c.incoming?.host ?? "";
        if (c.kind === "jmap") {
          try {
            host = new URL(c.server).host;
          } catch {
            host = c.server;
          }
        }
        serverLine = { id, text: host ? `${label} · ${host}` : label, note: c.outgoing ? `Outgoing mail: ${c.outgoing.host}.` : null };
      })
      .catch(() => {
        if (serverLine?.id === id) serverLine = null;
      });
  });
  const detailsName = $derived(detailsAccount?.name ?? "");
  // The field shows the saved name when the sheet opens and when the name changes under it.
  $effect(() => {
    nameDraft = detailsName;
  });

  /** The account whose password field is open, what was typed, and how the update went (ux-05). */
  let passwordFor = $state<number | null>(null);
  let passwordDraft = $state("");
  let passwordBusy = $state(false);
  let passwordError = $state<string | null>(null);
  let passwordNote = $state<string | null>(null);

  /** The account whose "Change account settings" sheet is open (card ux-41, D51). */
  let changingSettings = $state<number | null>(null);
  /** Found settings Repair filled into the change form (card ux-41, slice 2), or null for the stored ones. */
  let changePrefill = $state<ConnectionSettings | null>(null);
  /** The account whose Repair is open. */
  let repairing = $state<number | null>(null);
  let settingsNote = $state<string | null>(null);

  let adding = $state(false);
  /** What Add account adds: a mail account or a calendar subscription (card l-01). */
  let addKind = $state<"mail" | "subscription">("mail");
  /** The subscription whose address is being changed. */
  let changingAddress = $state<number | null>(null);
  /** A subscription being refreshed (Refresh now). */
  let refreshingSub = $state<number | null>(null);
  let subscriptionNote = $state<string | null>(null);
  let removing = $state<Account | null>(null);
  let removingOutbox = $state(0);
  let removeCancel = $state<HTMLButtonElement | null>(null);

  let identities = $state<Identity[]>([]);
  let signatureState = $state<SignatureState>({ pending: [], error: null });
  let autoReplies = $state<AutoRepliesState | null>(null);
  let rulesState = $state<RulesState | null>(null);
  let editingSignatures = $state(false);
  /** Templates and quick text of the chosen account (card ux-57, D62), the sheet that edits one, and the one asked about deleting. */
  let templatesState = $state<TemplatesState>({ templates: [], pending: [], error: null });
  let editingTemplate = $state<{ kind: TemplateKind; existing: Template | null } | null>(null);
  let deletingTemplate = $state<number | null>(null);
  let templateNote = $state<string | null>(null);
  let editingAutoReplies = $state(false);
  let editingRules = $state(false);
  let reporting = $state(false);
  let importing = $state(false);
  let importingFile = $state(false);
  let licenceNote = $state<string | null>(null);
  let updateState = $state<UpdateState | null>(null);
  let updateOffer = $state<UpdateOffer | null>(null);
  let updateBusy = $state<"checking" | "installing" | null>(null);
  let updateProgress = $state<UpdateProgress | null>(null);
  let updateNote = $state<string | null>(null);

  /** The accounts that provide mail, which the mail pages and imports are about (D59). */
  const mailAccounts = $derived(withMail(accounts));
  const account = $derived(mailAccounts.find((a) => a.id === accountId) ?? null);
  /** Pages and controls this shell cannot back (the web client, card p4-08). */
  const hiddenPages = $derived(new Set<Page>(bridge?.settings.hiddenPages ?? []));
  const hiddenControls = $derived(new Set(bridge?.settings.hidden ?? []));
  const nav = $derived(
    NAV.map((g) => ({ ...g, items: g.items.filter((i) => !hiddenPages.has(i.page)) })).filter((g) => g.items.length > 0),
  );
  const shownHits = $derived(hits.filter((h) => !hiddenPages.has(h.page)));
  const mailPage = $derived(
    page === "signatures" || page === "templates" || page === "auto-replies" || page === "rules" || page === "categories",
  );
  /** The chosen account's master list of categories (card p4-23). */
  let categoryList = $state<CategoryDef[]>([]);

  async function saveCategories(list: CategoryDef[]) {
    if (!bridge || accountId === null) return;
    await bridge.setCategoryList(accountId, list);
    categoryList = list;
    await notifyChanged("mail");
  }

  let poll: ReturnType<typeof setInterval> | undefined;
  const stops: (() => void)[] = [];

  let dialogEl = $state<HTMLElement | null>(null);
  /** What had the focus before the dialog opened; it gets it back. */
  let opener: HTMLElement | null = null;

  /** An inner dialog or field that Escape closes first. */
  const innerOpen = $derived(
    adding || detailsFor !== null || removing !== null || passwordFor !== null || changingSettings !== null || repairing !== null || editingSignatures || editingTemplate !== null || editingAutoReplies ||
      editingRules || reporting || importing || importingFile,
  );

  /** Escape closes the dialog unless something inside takes it; Tab stays inside. */
  function dialogKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      if (e.defaultPrevented || innerOpen) return;
      e.preventDefault();
      onclose?.();
    } else if (e.key === "Tab" && dialogEl) {
      const items = Array.from(
        dialogEl.querySelectorAll<HTMLElement>(
          "button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [href], [tabindex]:not([tabindex='-1'])",
        ),
      ).filter((el) => el.offsetParent !== null);
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      if (e.shiftKey && (document.activeElement === first || document.activeElement === dialogEl)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  }

  /** Focuses and selects a field when it appears. */
  function focusOnMount(node: HTMLInputElement) {
    node.focus();
    node.select();
  }

  function errorText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  /** Tells the main view (and other windows) that something it shows has changed. */
  async function notifyChanged(topic: SettingsTopic) {
    if (embedded) onchanged?.(topic);
    else await bridge?.settingsChanged(topic);
  }

  async function act(work: () => Promise<void>) {
    error = null;
    try {
      await work();
    } catch (e) {
      error = errorText(e);
    }
  }

  onMount(async () => {
    if (embedded) {
      opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      dialogEl?.focus();
    }
    try {
      const b = await getBridge();
      bridge = b;
      version = await b.coreVersion();
      notifications = await b.getNotifications();
      await loadAccounts();
      await loadPrivacy();
      await loadNotify();
      updateState = await b.getUpdateState();
      stops.push(await b.onUpdateProgress((p) => (updateProgress = p)));
      stops.push(await b.onSettingsPage((p) => void show(p)));
      stops.push(await b.onSettingsChanged((topic) => void changed(topic)));
      stops.push(await b.onMailCoverage(() => offlineSoon()));
      poll = setInterval(() => {
        void loadMail();
        void loadOffline();
      }, POLL_MS);
      await show(page);
      if (embedded) {
        await tick();
        dialogEl?.querySelector<HTMLElement>(".nav button.active")?.focus();
      }
    } catch (e) {
      startError = errorText(e);
    }
  });

  // In a dialog, the main view asks for another page by changing `initial`.
  let shownInitial = untrack(() => initial);
  $effect(() => {
    const next = initial;
    if (!embedded || next === undefined || next === shownInitial) return;
    shownInitial = next;
    if (untrack(() => bridge) !== null) void show(next);
  });

  onDestroy(() => {
    if (embedded && opener?.isConnected) opener.focus();
    clearInterval(poll);
    clearTimeout(offlineTimer);
    for (const stop of stops) stop();
  });

  async function show(next: Page) {
    // "password-<id>": the Accounts page with that account's password field open (the sign-in banner).
    const target = passwordTarget(next);
    if (target !== null) {
      next = "accounts";
      openPassword(target);
    }
    // "server-<id>": the Accounts page with that account's "Change account settings" open (ux-41).
    const server = serverTarget(next);
    if (server !== null) {
      next = "accounts";
      if (!hiddenControls.has("account-settings")) openServerSettings(server);
    }
    // "rules-<id>", "auto-replies-<id>": the page for the main window's selected folder's account (D50).
    const mail = accountPageTarget(next);
    if (mail !== null) {
      next = mail.page;
      if (mailAccounts.some((a) => a.id === mail.accountId) && accountId !== mail.accountId) chooseAccount(mail.accountId);
    }
    if (hiddenPages.has(next)) next = "accounts";
    page = next;
    error = null;
    licenceNote = null;
    // A dialog leaves the page's address alone.
    if (!embedded) history.replaceState(null, "", `#${next}`);
    if (next === "import" && bridge) {
      // An unfinished import opens its dialog at once.
      const jobs = await bridge.importJobs();
      if (jobs.some((j) => j.state !== "done")) importing = true;
    }
    await loadMail();
  }

  async function changed(topic: SettingsTopic) {
    if (topic === "accounts") await loadAccounts();
    else if (topic === "appearance") prefs = refreshAppearance();
    else if (topic === "notifications" && bridge) {
      notifications = await bridge.getNotifications();
      await loadNotify();
    } else if (topic === "privacy") await loadPrivacy();
  }

  async function loadPrivacy() {
    if (bridge) privacy = await bridge.getPrivacy();
  }

  async function loadNotify() {
    if (bridge) notify = await bridge.getNotifySettings();
  }

  function openHit(target: Page) {
    query = "";
    void show(target);
  }

  async function setPolicy(policy: RemoteImagesPolicy) {
    await act(async () => {
      await bridge!.setRemoteImages(policy);
      await loadPrivacy();
    });
  }

  async function removeSender(email: string) {
    await act(async () => {
      await bridge!.removeAllowedSender(email);
      await loadPrivacy();
    });
  }

  async function removeDomain(domain: string) {
    await act(async () => {
      await bridge!.removeAllowedDomain(domain);
      await loadPrivacy();
    });
  }

  async function toggleFolder(accountId: number, folderId: number, on: boolean) {
    const folders = notify.accounts.find((a) => a.accountId === accountId)?.folders ?? [];
    const ids = folders.filter((f) => (f.id === folderId ? on : f.notify)).map((f) => f.id);
    await act(async () => {
      await bridge!.setNotifyFolders(accountId, ids);
      await loadNotify();
    });
  }

  async function setDockBadge(on: boolean) {
    await act(async () => {
      await bridge!.setDockBadge(on);
      await loadNotify();
    });
  }

  /** Keyboard: after a rename, a removal or adding an account is dismissed,
   * the focus returns to the button that started it, not to the page (ux-03). */
  async function focusAfter(selector: string) {
    await tick();
    document.querySelector<HTMLElement>(selector)?.focus();
  }

  function cancelRemove() {
    const id = removing?.id;
    removing = null;
    if (id !== undefined) void focusAfter(`[data-remove-account="${id}"]`);
  }

  /** Opens the details sheet of an account (a click on its row, or "Account details…" in its menu). */
  function openDetails(id: number, tab: DetailsTab = "general") {
    const a = accounts.find((x) => x.id === id);
    if (!a) return;
    nameDraft = a.name;
    detailsTab = tab;
    detailsFor = id;
  }

  function closeDetails() {
    const id = detailsFor;
    detailsFor = null;
    passwordFor = null;
    passwordDraft = "";
    passwordError = null;
    changingAddress = null;
    removing = null;
    if (id !== null) void focusAfter(`[data-open-details="${id}"]`);
  }

  /** A click on a row opens its details; the grip, the menu button and the like keep their own clicks. */
  function rowClick(e: MouseEvent, a: Account) {
    if ((e.target as HTMLElement).closest("button:not(.open)")) return;
    openDetails(a.id);
  }

  /** A press anywhere on a row but its buttons can start a reorder, as on the grip. */
  function rowPress(e: PointerEvent, a: Account) {
    if ((e.target as HTMLElement).closest("button:not(.open)") || accounts.length < 2) return;
    gripPress(e, a);
  }

  /**
   * What the dot of a row says. The Settings window does not see sync errors (the main window
   * does), so the dot reports what it can read here: a stored quota that is full and changes held
   * for a switched mailbox that were not made.
   */
  function attention(a: Account): { level: "ok" | "warn"; text: string } {
    if (quotas[a.id]?.level === "full") return { level: "warn", text: "The mailbox is full" };
    if ((locals[a.id]?.heldDropped ?? 0) > 0) return { level: "warn", text: "Some changes were not made; open the details" };
    return { level: "ok", text: "No problems reported" };
  }

  function openPassword(id: number) {
    // The password field is in the account's details sheet.
    detailsFor = id;
    detailsTab = "server";
    passwordFor = id;
    passwordDraft = "";
    passwordError = null;
    passwordNote = null;
  }

  function openServerSettings(id: number, prefill: ConnectionSettings | null = null) {
    settingsNote = null;
    repairing = null;
    changePrefill = prefill;
    changingSettings = id;
  }

  function closeServerSettings() {
    const id = changingSettings;
    changingSettings = null;
    changePrefill = null;
    if (id !== null) void focusAfter(`[data-server-settings="${id}"]`);
  }

  function openRepair(id: number) {
    settingsNote = null;
    changingSettings = null;
    changePrefill = null;
    repairing = id;
  }

  function closeRepair() {
    const id = repairing;
    repairing = null;
    if (id !== null) void focusAfter(`[data-repair="${id}"]`);
  }

  /** New settings were saved; the account reconnects and the list is read again. */
  async function serverSettingsSaved(a: Account) {
    settingsNote = `The server settings of ${a.name} were saved. nomailer is reconnecting; nothing is downloaded again.`;
    closeServerSettings();
    await loadAccounts();
    if (embedded) onchanged?.("accounts");
  }

  function cancelPassword() {
    const id = passwordFor;
    passwordFor = null;
    passwordDraft = "";
    passwordError = null;
    if (id !== null) void focusAfter(`[data-update-password="${id}"]`);
  }

  /** Signs in with the new password; the shell stores it only when the server accepts it. */
  async function savePassword(a: Account) {
    if (!bridge || passwordBusy || passwordDraft === "") return;
    passwordBusy = true;
    passwordError = null;
    try {
      await bridge.updatePassword(a.id, passwordDraft);
      passwordFor = null;
      passwordNote = `The password for ${a.username} was updated.`;
      if (embedded) onchanged?.("accounts");
      void focusAfter(`[data-update-password="${a.id}"]`);
    } catch (e) {
      passwordError = passwordFailure(e);
    } finally {
      // The typed password is not kept once it was used.
      passwordDraft = passwordError === null ? "" : passwordDraft;
      passwordBusy = false;
    }
  }

  function focusButton(node: HTMLButtonElement) {
    node.focus();
  }

  /** Leaves the page for the server's sign-in; the page comes back signed in. */
  async function signInAgain() {
    if (!bridge?.oauth || passwordBusy) return;
    passwordBusy = true;
    passwordError = null;
    try {
      await bridge.oauth.signIn();
    } catch (e) {
      passwordError = errorText(e);
      passwordBusy = false;
    }
  }

  function cancelAdd() {
    adding = false;
    addKind = "mail";
    void focusAfter("[data-add-account]");
  }

  async function refreshNow(a: Account) {
    if (!bridge) return;
    refreshingSub = a.id;
    subscriptionNote = null;
    try {
      const r = await bridge.refreshSubscription(a.id);
      subscriptionNote = r.full ? `${a.name} was refreshed.` : `${a.name} has not changed since it was last read.`;
    } catch (e) {
      subscriptionNote = `${a.name}: ${errorText(e)}`;
    } finally {
      refreshingSub = null;
    }
  }

  async function addressChanged(a: Account) {
    changingAddress = null;
    subscriptionNote = `The address of ${a.name} was changed.`;
    await loadAccounts();
    if (embedded) onchanged?.("accounts");
  }

  /** Saves the name typed in the details sheet when the field is left or Enter is pressed. */
  async function saveName(a: Account) {
    const name = nameDraft.trim();
    if (name === "" || name === a.name) {
      nameDraft = a.name;
      return;
    }
    await act(async () => {
      await bridge!.renameAccount(a.id, name);
      await loadAccounts();
    });
  }

  async function chooseDefault(id: number) {
    await act(async () => {
      await bridge!.setDefaultAccount(id);
      await loadAccounts();
    });
  }

  /** Moves or drags an account (D50): a local preference of this device, stored at once and read back. */
  async function orderAccounts(ids: number[]) {
    await act(async () => {
      await bridge!.setAccountOrder(ids);
      await loadAccounts();
    });
  }
  async function chooseColour(id: number, colour: number) {
    await act(async () => {
      await bridge!.setAccountColour(id, colour);
      await loadAccounts();
    });
  }
  /** Moves an account one place among the own accounts (Alt+Up or Alt+Down on its
   * handle, or Move up and Move down in its "More actions" menu) and says where it went. */
  async function moveBy(a: Account, by: -1 | 1, refocus: string) {
    const ids = accounts.map((x) => x.id);
    const next = moveAccount(ids, a.id, by);
    if (next.every((id, i) => id === ids[i])) return;
    await orderAccounts(next);
    const place = accounts.findIndex((x) => x.id === a.id);
    if (place >= 0) orderNote = movedText(a.name, place, accounts.length);
    // The row was moved in the page, which takes the focus off its controls.
    void focusAfter(`[${refocus}="${a.id}"]`);
  }
  function gripKey(e: KeyboardEvent, a: Account) {
    if (!e.altKey || e.metaKey || e.ctrlKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    void moveBy(a, e.key === "ArrowUp" ? -1 : 1, "data-grip");
  }
  /** What the screen reader hears after a move; read from a live region. */
  let orderNote = $state("");
  /** The account whose "More actions" menu is open, and where. */
  let menuFor = $state<{ id: number; x: number; y: number } | null>(null);
  function openAccountMenu(e: MouseEvent, id: number) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    // Under the button, its right edge on the button's (the menu is 13rem wide).
    menuFor = { id, x: Math.max(4, box.right - 13 * 16), y: box.bottom + 4 };
  }
  function accountMenu(a: Account, place: number): MenuItem[] {
    const run = (work: () => void) => () => {
      menuFor = null;
      work();
    };
    const items: MenuItem[] = [{ label: "Account details…", onselect: run(() => openDetails(a.id)) }];
    const move: MenuItem[] =
      accounts.length > 1
        ? [
            { label: "Move up", separator: true, disabled: place === 0, onselect: run(() => void moveBy(a, -1, "data-account-menu")) },
            { label: "Move down", disabled: place === accounts.length - 1, onselect: run(() => void moveBy(a, 1, "data-account-menu")) },
          ]
        : [];
    const remove: MenuItem = {
      label: "Remove…",
      separator: true,
      danger: true,
      onselect: run(() => {
        openDetails(a.id);
        void askRemove(a);
      }),
    };
    if (!hasMail(a)) {
      // A calendar subscription (card l-01): its address, not a password.
      items.push({
        label: "Change address…",
        disabled: changingAddress === a.id,
        onselect: run(() => {
          openDetails(a.id, "subscription");
          changingAddress = a.id;
        }),
      });
      items.push(...move, remove);
      return items;
    }
    if (!hiddenControls.has("account-settings")) items.push({ label: "Change settings…", onselect: run(() => openServerSettings(a.id)) });
    items.push({
      label: a.signIn === "server" ? "Sign in again…" : "Update password…",
      disabled: passwordFor === a.id,
      onselect: run(() => {
        openDetails(a.id, "server");
        openPassword(a.id);
      }),
    });
    if (!hiddenControls.has("account-settings")) {
      items.push({ label: "Repair…", onselect: run(() => openRepair(a.id)) });
    }
    if (accounts.length > 1 && !hiddenControls.has("default-account")) {
      items.push({ label: "Set as default", separator: true, disabled: a.isDefault, onselect: run(() => void chooseDefault(a.id)) });
    }
    items.push(...move, remove);
    return items;
  }
  let draggingAccount = $state<number | null>(null);
  let dropAccountBefore = $state<number | null | undefined>(undefined);
  /**
   * The rows as shown. While one is dragged, its copy floats with the pointer and the row is
   * replaced by a gap of the same height at the place it would take, so the other rows keep their
   * size (card ux-64).
   */
  const slots = $derived.by((): ({ gap: false; account: Account } | { gap: true })[] => {
    if (draggingAccount === null) return accounts.map((account) => ({ gap: false, account }));
    const at = accounts.findIndex((x) => x.id === draggingAccount);
    if (at < 0) return accounts.map((account) => ({ gap: false, account }));
    const others = accounts.filter((x) => x.id !== draggingAccount);
    let place = at;
    if (dropAccountBefore !== undefined && dropAccountBefore !== draggingAccount) {
      place = dropAccountBefore === null ? others.length : others.findIndex((x) => x.id === dropAccountBefore);
      if (place < 0) place = at;
    }
    const shown: ({ gap: false; account: Account } | { gap: true })[] = others.map((account) => ({ gap: false, account }));
    shown.splice(place, 0, { gap: true });
    return shown;
  });
  /** A press on the grip or the row: a reorder follows if the pointer moves (pointer events, not HTML5 drag; see `lib/rowDrag.ts`). */
  function gripPress(e: PointerEvent, a: Account) {
    if (!startsRowDrag(e) || removing !== null) return;
    e.stopPropagation();
    const ids = accounts.map((x) => x.id);
    let last: ReorderTarget | null = null;
    trackRowDrag<ReorderTarget>(e, {
      label: () => a.name,
      ghostOf: () => document.querySelector<HTMLElement>(`[data-account-row="${a.id}"]`),
      // Over the gap the place does not change; elsewhere it is the row's half under the pointer.
      at: (doc, x, y) => {
        if (doc.elementFromPoint(x, y)?.closest("[data-drop-gap]")) return last;
        last = reorderAt(doc, "accounts", ids, x, y);
        return last;
      },
      begin: () => (draggingAccount = a.id),
      over: (t) => (dropAccountBefore = t === null ? undefined : t.before),
      drop: (t) => {
        if (t === null) return;
        const next = reordered(ids, a.id, t.before);
        if (next.some((id, i) => id !== ids[i])) void orderAccounts(next);
      },
      end: () => {
        draggingAccount = null;
        dropAccountBefore = undefined;
      },
    });
  }

  async function dismissDropped(id: number) {
    if (!bridge) return;
    await bridge.dismissDroppedChanges(id).catch(() => undefined);
    await loadAccounts();
  }

  /** Reads each account's offline mail again (the numbers move while the background downloads). */
  async function loadOffline() {
    if (!bridge) return;
    const read: Record<number, OfflineMail> = {};
    for (const a of withMail(accounts)) {
      const o = await bridge.offlineMail(a.id, true).catch(() => null);
      if (o) read[a.id] = o;
    }
    offlineMail = read;
  }

  let offlineTimer: ReturnType<typeof setTimeout> | undefined;
  /** After a page of the background download: at most once a second. */
  function offlineSoon() {
    if (offlineTimer !== undefined) return;
    offlineTimer = setTimeout(() => {
      offlineTimer = undefined;
      void loadOffline();
    }, 1000);
  }

  async function changePolicy(a: Account, windowMonths: number, cacheMb: number | null) {
    if (!bridge) return;
    try {
      await bridge.setBodyPolicy(a.id, windowMonths, cacheMb);
      delete offlineError[a.id];
    } catch (e) {
      offlineError[a.id] = errorText(e);
    }
    await loadOffline();
  }

  /** "Raise limit" in the storage notice: the Storage limit select takes the focus. */
  function raiseLimit(id: number) {
    document.querySelector<HTMLElement>(`[data-offline-limit="${id}"]`)?.focus();
  }

  async function loadAccounts() {
    if (!bridge) return;
    // Settings are about the user's own accounts; what others share is
    // listed under the account it comes through (cards p4-16, p4-17).
    accounts = (await bridge.listAccounts()).filter((a) => !isLinked(a));
    const read: Record<number, Quota> = {};
    const sharedRead: Record<number, LinkedSummary[]> = {};
    const localRead: Record<number, LocalMailStatus> = {};
    for (const a of withMail(accounts)) {
      const q = await bridge.accountQuota(a.id).catch(() => null);
      if (q) read[a.id] = q;
      const l = await bridge.localMailStatus(a.id).catch(() => null);
      if (l && (l.count > 0 || l.heldDropped > 0 || l.heldWaiting > 0 || l.uploadPending)) localRead[a.id] = l;
      const list = await bridge.sharedWithMe(a.id).catch(() => []);
      if (list.length > 0) sharedRead[a.id] = list;
    }
    quotas = read;
    await loadOffline();
    locals = localRead;
    shared = sharedRead;
    const mail = withMail(accounts);
    if (accountId === null || !mail.some((a) => a.id === accountId)) {
      let remembered: number | null = null;
      try {
        remembered = Number(localStorage.getItem(ACCOUNT_KEY)) || null;
      } catch {
        // The first account is shown.
      }
      accountId = mail.find((a) => a.id === remembered)?.id ?? mail[0]?.id ?? null;
    }
  }

  function chooseAccount(id: number) {
    accountId = id;
    identities = [];
    autoReplies = null;
    rulesState = null;
    try {
      localStorage.setItem(ACCOUNT_KEY, String(id));
    } catch {
      // The choice then lasts until the window closes.
    }
    void loadMail();
  }

  /** Reads the chosen account's signatures, automatic replies and rules from the store. */
  async function loadMail() {
    if (!bridge || accountId === null || !mailPage) return;
    const id = accountId;
    try {
      const [ids, sigs, replies, rules, categories, kept] = await Promise.all([
        bridge.listIdentities(id),
        bridge.getSignatureState(id),
        bridge.getAutoReplies(id),
        bridge.getRules(id),
        bridge.getCategoryList(id),
        bridge.getTemplates(id),
      ]);
      if (accountId !== id) return;
      categoryList = categories;
      templatesState = kept;
      identities = ids;
      signatureState = sigs;
      autoReplies = replies;
      // The dialog edits its own copy; do not swap rules under it.
      if (!editingRules) rulesState = rules;
    } catch {
      // The next poll tries again.
    }
  }

  async function saveTemplate(input: TemplateInput) {
    if (accountId === null || !editingTemplate) return;
    await bridge!.saveTemplate(accountId, editingTemplate.existing?.id ?? null, input);
    editingTemplate = null;
    await loadMail();
    await notifyChanged("mail");
  }

  async function removeTemplate(id: number) {
    deletingTemplate = null;
    await act(async () => {
      await bridge!.deleteTemplate(id);
      await loadMail();
      await notifyChanged("mail");
    });
  }

  async function exportTemplate(id: number) {
    templateNote = null;
    await act(async () => {
      const name = await bridge!.exportTemplate(id);
      if (name) templateNote = `Saved ${name}.`;
    });
  }

  async function importTemplates() {
    if (accountId === null) return;
    const id = accountId;
    templateNote = null;
    await act(async () => {
      const done = await bridge!.importTemplates(id);
      if (!done) return;
      templateNote =
        done.imported === 0
          ? "No template was imported. Choose message files (.eml) with some text in them."
          : `Imported ${done.imported}${done.skipped > 0 ? `; ${done.skipped} could not be used` : ""}.`;
      await loadMail();
      await notifyChanged("mail");
    });
  }

  async function mailSaved() {
    await loadMail();
    await notifyChanged("mail");
  }

  // ---- appearance -----------------------------------------------------------

  function setPref<K extends keyof Prefs>(key: K, value: Prefs[K]) {
    savePref(() => localStorage, key, value);
    prefs = refreshAppearance();
    void notifyChanged("appearance");
  }

  async function setNotifications(on: boolean) {
    await act(async () => {
      await bridge!.setNotifications(on);
      notifications = on;
      await notifyChanged("notifications");
    });
  }

  // ---- accounts -------------------------------------------------------------

  async function askRemove(a: Account) {
    if (!bridge) return;
    removing = a;
    removingOutbox = 0;
    try {
      if (hasMail(a)) removingOutbox = (await bridge.listOutbox(a.id)).length;
    } catch {
      // The warning is left out; removing still asks.
    }
    await tick();
    removeCancel?.focus();
  }

  async function remove() {
    const gone = removing;
    if (!bridge || !gone) return;
    await act(async () => {
      await bridge!.removeAccount(gone.id);
      removing = null;
      detailsFor = null;
      await loadAccounts();
      if (embedded) onchanged?.("accounts");
    });
  }

  async function added() {
    adding = false;
    addKind = "mail";
    await loadAccounts();
    // The desktop shell tells its windows itself; a dialog tells the main view.
    if (embedded) onchanged?.("accounts");
  }

  // ---- mail settings ----------------------------------------------------------

  async function saveSignatures(changes: Map<number, SignatureChange>) {
    if (!bridge || accountId === null) return;
    for (const [identityId, change] of changes) {
      await bridge.setSignature(accountId, identityId, change.html, change.reply);
    }
    editingSignatures = false;
    await mailSaved();
  }

  async function saveAutoReplies(fields: AutoReplyFields) {
    if (!bridge || accountId === null) return;
    await bridge.setAutoReplies(accountId, fields);
    editingAutoReplies = false;
    await mailSaved();
  }

  let unblockError = $state<string | null>(null);

  /** Removes a blocked sender (card p4-19); saved through the rules like any rule change. */
  async function unblock(address: string) {
    if (!bridge || accountId === null) return;
    unblockError = null;
    try {
      await bridge.unblockSender(accountId, address);
      await mailSaved();
    } catch (e) {
      unblockError = errorText(e);
    }
  }

  async function saveRules(rules: Rule[], replaceForeign: boolean) {
    if (!bridge || accountId === null) return;
    await bridge.setRules(accountId, rules, replaceForeign);
    editingRules = false;
    await mailSaved();
  }

  function replyWindow(r: AutoRepliesState): string {
    if (r.from === null && r.until === null) return "Until you turn them off";
    const from = r.from === null ? null : longDate(r.from / 1000);
    const until = r.until === null ? null : longDate(r.until / 1000);
    if (from && until) return `From ${from} until ${until}`;
    return from ? `From ${from}` : `Until ${until}`;
  }

  async function chooseChannel(channel: UpdateChannel) {
    updateNote = null;
    updateOffer = null;
    try {
      await bridge!.setUpdateChannel(channel);
      updateState = await bridge!.getUpdateState();
    } catch (e) {
      updateNote = errorText(e);
    }
  }

  async function checkForUpdate() {
    updateNote = null;
    updateOffer = null;
    updateBusy = "checking";
    try {
      updateOffer = await bridge!.checkForUpdate();
      if (!updateOffer) updateNote = "nomailer is up to date.";
    } catch (e) {
      updateNote = errorText(e);
    } finally {
      updateBusy = null;
    }
  }

  async function installUpdate() {
    updateNote = null;
    updateProgress = null;
    updateBusy = "installing";
    try {
      // On success the app restarts, so this call does not return.
      await bridge!.installUpdate();
    } catch (e) {
      updateNote = errorText(e);
      updateOffer = null;
      updateBusy = null;
    }
  }

  async function openLicences() {
    licenceNote = null;
    try {
      await bridge?.openLicences();
    } catch (e) {
      licenceNote = errorText(e);
    }
  }
</script>

{#snippet accountPicker()}
  {#if mailAccounts.length > 1}
    <label class="picker">
      Account
      <select value={accountId} onchange={(e) => chooseAccount(Number(e.currentTarget.value))}>
        {#each mailAccounts as a (a.id)}
          <option value={a.id}>{a.name} ({a.username})</option>
        {/each}
      </select>
    </label>
  {/if}
{/snippet}

{#snippet titlebar()}
  {#if embedded}
    <header class="titlebar embedded-bar">
      <span id="settings-dialog-title">Settings</span>
      <button class="icon-button close" aria-label="Close Settings" onclick={() => onclose?.()}><Icon name="close" /></button>
    </header>
  {:else}
    <header class="titlebar" data-tauri-drag-region>Settings</header>
  {/if}
{/snippet}

{#if embedded}
  <div class="settings-scrim" role="presentation">
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape closes and Tab stays inside, as in a modal dialog) -->
    <div
      class="settings-dialog"
      role="dialog"
      aria-modal="true"
      aria-labelledby="settings-dialog-title"
      tabindex="-1"
      bind:this={dialogEl}
      onkeydown={dialogKey}
    >
      {@render body()}
    </div>
  </div>
{:else}
  {@render body()}
{/if}

{#snippet body()}
<div class="window" class:embedded>
  {@render titlebar()}
  {#if startError}
    <p role="alert" class="error pad">Could not reach the core: {startError}</p>
  {:else}
    <nav class="nav" aria-label="Settings">
      <div class="search">
        <Icon name="search" size={14} />
        <input
          type="search"
          placeholder="Search settings"
          aria-label="Search settings"
          bind:value={query}
          onkeydown={(e) => {
            if (e.key === "Escape") {
              // A dialog closes on the next Escape, not on this one.
              if (query !== "") e.preventDefault();
              query = "";
            }
            else if (e.key === "Enter" && shownHits[0]) openHit(shownHits[0].page);
          }}
        />
      </div>
      {#if query.trim() !== ""}
        <ul class="hits" aria-label="Search results">
          {#each shownHits as hit (hit.page + hit.title)}
            <li>
              <button onclick={() => openHit(hit.page)}>
                <span class="hit-title">{hit.title}</span>
                {#if hit.within}<span class="hit-within">{hit.within}</span>{/if}
              </button>
            </li>
          {:else}
            <li class="none" role="status">No settings match “{query.trim()}”.</li>
          {/each}
        </ul>
      {:else}
      <div class="nav-pages" use:rovingToolbar={"vertical"}>
      {#each nav as group, g (g)}
        {#if group.group}<p class="group">{group.group}</p>{/if}
        <ul>
          {#each group.items as item (item.page)}
            <li>
              <button
                class:active={page === item.page}
                aria-current={page === item.page ? "page" : undefined}
                onclick={() => void show(item.page)}><Icon name={item.icon} />{item.label}</button
              >
            </li>
          {/each}
        </ul>
      {/each}
      </div>
      {/if}
    </nav>

    <main class="page">
      {#if error}
        <p role="alert" class="error">{error}</p>
      {/if}

      {#if page === "accounts"}
        <div class="head">
          <div>
            <h1>Accounts</h1>
            <p class="lead">
              {bridge?.settings.passwordsKept === "memory"
                ? "The mail accounts in this browser tab. Passwords stay in the tab's memory only and are gone when it closes."
                : "The mail accounts and calendar subscriptions on this computer. Passwords and calendar addresses are kept in the system keychain."}
            </p>
          </div>
          <button class="primary" data-add-account onclick={() => (adding = true)}><Icon name="plus" />Add account…</button>
        </div>
        {#if adding && bridge}
          {#snippet kindSwitch()}
            {#if bridge?.offersSubscriptions}
              <Segmented
                label="What to add"
                value={addKind}
                options={[
                  { value: "mail", label: "Email account" },
                  { value: "subscription", label: "Calendar subscription" },
                ]}
                onchange={(v) => (addKind = v)}
              />
            {/if}
          {/snippet}
          {#if addKind === "subscription"}
            <Sheet icon="calendar" step="Add account · calendar subscription" title="Subscribe to a calendar" onclose={cancelAdd}>
              {@render kindSwitch()}
              <SubscribeForm {bridge} sheet onadded={() => void added()} oncancel={cancelAdd} />
            </Sheet>
          {:else}
            <AddAccount {bridge} sheet lead={kindSwitch} onadded={() => void added()} oncancel={cancelAdd} />
          {/if}
        {/if}
        <section class="section accounts" class:several={accounts.length > 1} data-reorder-group="accounts">
          {#each slots as slot (slot.gap ? "gap" : slot.account.id)}
            {#if slot.gap}
              <div class="row account-gap" data-drop-gap aria-hidden="true"></div>
            {:else}
              {@const a = slot.account}
              {@const place = accounts.indexOf(a)}
              {@const several = accounts.length > 1}
              {@const colour = accountColour(accounts, a.id)}
              {@const health = attention(a)}
              <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events (the name is a button that opens the details; the handle takes Alt+Up and Alt+Down, and the More actions menu has Move up and Move down) -->
              <div
                class="row account"
                data-account-row={a.id}
                data-reorder={a.id}
                onclick={(e) => rowClick(e, a)}
                onpointerdown={(e) => rowPress(e, a)}
              >
                {#if several}
                  <button
                    type="button"
                    class="grip"
                    data-grip={a.id}
                    aria-label="Reorder {a.name}"
                    aria-describedby="grip-hint"
                    title="Drag to reorder, or press Alt+Up or Alt+Down"
                    disabled={removing !== null}
                    onkeydown={(e) => gripKey(e, a)}
                    onpointerdown={(e) => gripPress(e, a)}
                    ><svg viewBox="0 0 10 16" width="10" height="16" aria-hidden="true"
                      >{#each [3, 8, 13] as y (y)}<circle cx="3" cy={y} r="1.3" /><circle cx="7" cy={y} r="1.3" />{/each}</svg
                    ></button
                  >
                {/if}
                <span class="initial" class:coloured={colour !== null} style={colour === null ? "" : `--acct: var(--cal-${colour});`} aria-hidden="true"
                  >{accountInitials(a)}</span
                >
                <button type="button" class="text open" data-open-details={a.id} aria-label="Account details, {a.name}" aria-haspopup="dialog">
                  <span class="label name-line"
                    ><span class="truncate" title={a.name}>{a.name}</span>{#if a.isDefault && several}<span class="badge">Default</span>{/if}</span
                  >
                  {#if hasMail(a)}
                    <span class="desc truncate" title={a.username}>{a.username}</span>
                  {:else}
                    <span class="desc truncate" data-subscription-row={a.id}
                      >{calendarOnly(a) ? "Calendar subscription" : "Calendars and contacts"}{a.host ? ` · ${a.host}` : ""}</span
                    >
                  {/if}
                </button>
                <span class="status-dot {health.level}" data-sync-dot={health.level} role="img" aria-label={health.text} title={health.text}></span>
                <button
                  type="button"
                  class="quiet more"
                  data-account-menu={a.id}
                  aria-label="More actions for {a.name}"
                  aria-haspopup="menu"
                  aria-expanded={menuFor?.id === a.id}
                  title="More actions"
                  disabled={removing !== null}
                  onclick={(e) => openAccountMenu(e, a.id)}><Icon name="more" /></button
                >
                <span class="chev" aria-hidden="true"><Icon name="chevronRight" /></span>
              </div>
              {#if menuFor?.id === a.id}
                <ContextMenu x={menuFor.x} y={menuFor.y} label="Actions for {a.name}" items={accountMenu(a, place)} onclose={() => (menuFor = null)} />
              {/if}
            {/if}
          {:else}
            <p class="row desc">No accounts yet.</p>
          {/each}
        </section>
        {#if detailsAccount}
          {@const a = detailsAccount}
          {@const q = quotas[a.id]}
          {@const several = accounts.length > 1}
          {@const colour = accountColour(accounts, a.id)}
          {@const health = attention(a)}
          {@const mail = hasMail(a)}
          {@const tabs = detailsTabs(a)}
          {@const tab = tabs.some((t) => t.id === detailsTab) ? detailsTab : "general"}
          {@const line = serverLine?.id === a.id ? serverLine.text : null}
          <Sheet label="Account details" step="Account details" title={a.name} hint={mail ? `${a.username}${line ? ` · ${line.split(" · ")[0]}` : ""}` : `${calendarOnly(a) ? "Calendar subscription" : "Calendars and contacts"}${a.host ? ` · ${a.host}` : ""}`} width="min(620px, 94vw)" onclose={closeDetails}>
            {#snippet lead()}
              <span class="initial big" class:coloured={colour !== null} style={colour === null ? "" : `--acct: var(--cal-${colour});`} aria-hidden="true">{accountInitials(a)}</span>
            {/snippet}
            {#snippet status()}
              <span class="ad-sync" data-details-sync={health.level}
                >{#if a.isDefault && several}<span class="badge">Default</span>{/if}<span class="status-dot {health.level}"></span>{health.text}</span
              >
            {/snippet}
            <div class="ad-tabs" role="tablist" aria-label="Account details" tabindex="-1" onkeydown={(e) => tabKey(e, tabs)}>
              {#each tabs as t (t.id)}
                <button
                  type="button"
                  role="tab"
                  id="ad-tab-{t.id}"
                  class="ad-tab"
                  data-details-tab={t.id}
                  aria-selected={tab === t.id}
                  aria-controls="ad-panel"
                  tabindex={tab === t.id ? 0 : -1}
                  onclick={() => (detailsTab = t.id)}>{t.label}</button
                >
              {/each}
            </div>
            <div class="ad-panel" id="ad-panel" role="tabpanel" aria-labelledby="ad-tab-{tab}" tabindex="-1">
              {#if tab === "general"}
                <div class="ad-sec">
                  <label class="ad-f">
                    <span>Name</span>
                    <input
                      class="name"
                      aria-label="Account name"
                      maxlength="80"
                      data-account-name={a.id}
                      bind:value={nameDraft}
                      disabled={hiddenControls.has("rename-account")}
                      onblur={() => void saveName(a)}
                      onkeydown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          void saveName(a);
                        } else if (e.key === "Escape" && nameDraft !== a.name) {
                          // Escape first puts the name back; the next one closes the sheet.
                          e.preventDefault();
                          e.stopPropagation();
                          nameDraft = a.name;
                        }
                      }}
                    />
                  </label>
                  {#if colour !== null}
                    <div class="ad-f" role="group" aria-label="Colour of {a.name}">
                      <span>Colour</span>
                      <span class="ad-cols">
                        {#each COLOUR_NAMES as colourName, k (colourName)}
                          <button
                            type="button"
                            class="colour-option"
                            class:ring={colour === k + 1}
                            data-colour-option={k + 1}
                            style="--c: var(--cal-{k + 1});"
                            aria-label={colourName}
                            aria-pressed={colour === k + 1}
                            title={colourName}
                            disabled={removing !== null}
                            onclick={() => void chooseColour(a.id, k + 1)}
                          ></button>
                        {/each}
                      </span>
                    </div>
                  {/if}
                  {#if mail && several && !hiddenControls.has("default-account")}
                    <div class="ad-f">
                      <span>Default account</span>
                      {#if a.isDefault}
                        <span class="ad-q"><span class="badge">Default</span>New messages are sent from this account.</span>
                      {:else}
                        <button type="button" data-set-default={a.id} disabled={removing !== null} onclick={() => void chooseDefault(a.id)}>Set as default</button>
                      {/if}
                    </div>
                  {/if}
                  {#if q}
                    <div class="ad-f">
                      <span>Mailbox</span>
                      <span class="desc quota" class:error={q.level === "full"} data-quota-account={a.id} data-quota={q.level}>
                        Mailbox: {fileSize(q.used)} of {fileSize(q.limit)} used ({q.percent}%).{quotaAdvice(q) ? ` ${quotaAdvice(q)}` : ""}
                      </span>
                    </div>
                  {/if}
                  {#if offlineMail[a.id]?.kind === "downloads"}
                    <span class="desc" data-offline-mail={a.id}>Mail from this account is kept on this computer in full.</span>
                  {/if}
                  {#if locals[a.id]}
                    {@const l = locals[a.id]!}
                    {#if l.count > 0}
                      <span class="desc" data-local-mail={a.id}
                        >On this computer: {messages(l.count)}, {fileSize(l.bytes)}. Only on this Mac.{l.uploadPending ? " Uploaded to the server after the next sync." : ""}</span
                      >
                    {/if}
                    {#if l.heldWaiting > 0}
                      <span class="desc" data-held-waiting={a.id}
                        >{l.heldWaiting === 1 ? "One change waits" : `${l.heldWaiting} changes wait`} for {l.heldWaiting === 1 ? "its message" : "their messages"} to download from the new server.</span
                      >
                    {/if}
                    {#if l.heldDropped > 0}
                      <span class="desc" data-held-dropped={a.id}
                        >{l.heldDropped === 1 ? "One change was" : `${l.heldDropped} changes were`} not made: the {l.heldDropped === 1 ? "message is" : "messages are"} not on the new server.
                        <button type="button" class="link" onclick={() => void dismissDropped(a.id)}>Dismiss</button></span
                      >
                    {/if}
                  {/if}
                </div>
                {#if removing?.id === a.id}
                  <!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape cancels, as the Cancel button) -->
                  <div
                    class="ad-danger"
                    role="alertdialog"
                    aria-label="Remove account"
                    tabindex="-1"
                    onkeydown={(e) => {
                      if (e.key === "Escape") {
                        e.preventDefault();
                        cancelRemove();
                      }
                    }}
                  >
                    <div class="text">
                      <b>Remove {a.name}?</b>
                      <span class="desc">
                        {#if !mail}
                          Its events stored on this computer and its saved address are deleted. Nothing is sent anywhere.
                        {:else}
                          Its mail stored on this computer and its saved password are deleted. Mail on the server is not touched.{/if}{#if removingOutbox > 0}
                          {" "}{removingOutbox === 1 ? "One message" : `${removingOutbox} messages`} in the Outbox will not be sent.{/if}
                      </span>
                    </div>
                    <button bind:this={removeCancel} data-autofocus onclick={cancelRemove}>Cancel</button>
                    <button class="primary danger" onclick={() => void remove()}>Remove</button>
                  </div>
                {:else}
                  <div class="ad-danger">
                    <div class="text">
                      <b>Remove {mail ? "account" : "subscription"}</b>
                      <span class="desc"
                        >{mail
                          ? "Its mail stored on this computer and its saved password are deleted. Mail on the server is not touched."
                          : "Its events are removed from this computer. The published calendar is not touched."}</span
                      >
                    </div>
                    <button type="button" class="danger-text" data-remove-account={a.id} onclick={() => void askRemove(a)}>Remove…</button>
                  </div>
                {/if}
              {:else if tab === "server"}
                <div class="ad-sec">
                  <div class="ad-line">
                    <Icon name="mail" />
                    <div>
                      <b>{line ?? "Server and password"}</b>
                      <span class="desc">{serverLine?.id === a.id && serverLine.note ? serverLine.note : "Change the server, the password or check the settings."}</span>
                    </div>
                  </div>
                  {#if !hiddenControls.has("account-settings")}
                    <div class="ad-f">
                      <span>Server settings</span>
                      <button type="button" data-server-settings={a.id} title="Change account settings…" disabled={removing !== null} onclick={() => openServerSettings(a.id)}>Change settings…</button>
                    </div>
                  {/if}
                  <div class="ad-f">
                    <span>Password</span>
                    <button type="button" data-update-password={a.id} disabled={removing !== null || passwordFor === a.id} onclick={() => openPassword(a.id)}
                      >{a.signIn === "server" ? "Sign in again…" : "Update password…"}</button
                    >
                  </div>
                  {#if !hiddenControls.has("account-settings")}
                    <div class="ad-f">
                      <span>Something not working?</span>
                      <button type="button" data-repair={a.id} disabled={removing !== null} onclick={() => openRepair(a.id)}>Repair…</button>
                    </div>
                    <span class="desc">Repair compares these settings with the ones your address publishes and offers to fix differences.</span>
                  {/if}
                  {#if passwordFor === a.id && a.signIn === "server"}
                    <!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape cancels, as the Cancel button) -->
                    <div
                      class="row password sub-form"
                      role="group"
                      aria-label="Sign in again as {a.username}"
                      onkeydown={(e) => {
                        if (e.key === "Escape" && !passwordBusy) {
                          e.preventDefault();
                          cancelPassword();
                        }
                      }}
                    >
                      <div class="text">
                        <span class="label">Sign in again as {a.username}</span>
                        <span class="desc" class:error={passwordError !== null} role={passwordError ? "alert" : undefined}>
                          {passwordError ??
                            "This account signs in with the server, not with a password here. nomailer leaves this page to sign in and comes back; changes that have not reached the server yet are lost."}
                        </span>
                      </div>
                      <button type="button" onclick={cancelPassword} disabled={passwordBusy}>Cancel</button>
                      <button type="button" class="primary" data-autofocus use:focusButton disabled={passwordBusy} onclick={() => void signInAgain()}
                        >{passwordBusy ? "Opening…" : "Sign in"}</button
                      >
                    </div>
                  {:else if passwordFor === a.id}
                    <!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape cancels, as the Cancel button) -->
                    <form
                      class="row password sub-form"
                      aria-label="Update password for {a.username}"
                      onsubmit={(e) => {
                        e.preventDefault();
                        void savePassword(a);
                      }}
                      onkeydown={(e) => {
                        if (e.key === "Escape" && !passwordBusy) {
                          e.preventDefault();
                          cancelPassword();
                        }
                      }}
                    >
                      <div class="text">
                        <label class="label" for="password-{a.id}">New password for {a.username}</label>
                        <input
                          id="password-{a.id}"
                          type="password"
                          autocomplete="current-password"
                          spellcheck="false"
                          bind:value={passwordDraft}
                          disabled={passwordBusy}
                          aria-invalid={passwordError !== null}
                          aria-describedby="password-{a.id}-note"
                          data-autofocus
                          use:focusOnMount
                        />
                        <span class="desc" id="password-{a.id}-note" class:error={passwordError !== null} role={passwordError ? "alert" : undefined}>
                          {passwordError ?? "nomailer signs in with it first and keeps it only if the server accepts it. Your mail and the Outbox are kept."}
                        </span>
                      </div>
                      <button type="button" onclick={cancelPassword} disabled={passwordBusy}>Cancel</button>
                      <button type="submit" class="primary" disabled={passwordBusy || passwordDraft === ""}>{passwordBusy ? "Checking…" : "Save password"}</button>
                    </form>
                  {/if}
                </div>
              {:else if tab === "offline"}
              {#if offlineMail[a.id]}
                {@const o = offlineMail[a.id]!}
                {@const pct = usagePercent(o)}
                {@const notice = limitNotice(o)}
              <div class="ad-sec offline-mail" data-offline-mail={a.id} role="group" aria-label="Offline mail, {a.name}">
                {#if o.kind === "downloads"}
                  <span class="desc">Mail from this account is kept on this computer in full.</span>
                {:else}
                  <label class="field">
                    <span>Download message contents</span>
                    <select
                      data-offline-window={a.id}
                      value={String(o.windowMonths)}
                      onchange={(e) => void changePolicy(a, Number(e.currentTarget.value), o.cacheMb)}
                    >
                      {#each WINDOWS as w (w.months)}
                        <option value={String(w.months)}>{w.label}</option>
                      {/each}
                    </select>
                  </label>
                  <span class="desc">Older messages are downloaded when you open them. The message list always shows all mail.</span>
                  <label class="field">
                    <span>Storage limit</span>
                    <select
                      data-offline-limit={a.id}
                      value={o.cacheMb === null ? "none" : String(o.cacheMb)}
                      onchange={(e) => {
                        const v = e.currentTarget.value;
                        void changePolicy(a, o.windowMonths, v === "none" ? null : Number(v));
                      }}
                    >
                      {#each LIMITS as l (l.mb)}
                        <option value={l.mb === null ? "none" : String(l.mb)}>{l.label}</option>
                      {/each}
                    </select>
                  </label>
                  {#if pct !== null}
                    <span class="meter" role="progressbar" aria-label="Storage used" aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct}
                      ><span class="meter-fill" style:width="{pct}%"></span></span
                    >
                  {/if}
                  <span class="desc tertiary" data-offline-usage={a.id}>{usageText(o)}</span>
                  <span class="desc tertiary" data-offline-index={a.id}>{searchIndexText(o)}</span>
                  <span class="desc" data-offline-status={a.id} role="status">{statusLine(o)}</span>
                  {#if notice}
                    <span class="notice note limit-notice" data-offline-notice={a.id}
                      >{notice}
                      <button type="button" class="link" onclick={() => raiseLimit(a.id)}>Raise limit</button></span
                    >
                  {/if}
                  {#if offlineError[a.id]}
                    <span class="desc error" role="alert">{offlineError[a.id]}</span>
                  {/if}
                {/if}
              </div>
              {/if}
              {:else if tab === "sharing"}
              <div class="ad-sec" data-shared-with-me={a.id}>
                                {#each shared[a.id] ?? [] as s (s.accountId)}
                  <span class="desc">
                    <strong>{s.name}</strong>{s.ownerEmail && s.ownerEmail !== s.name ? ` (${s.ownerEmail})` : ""}: {summaryText(s)}
                  </span>
                  {#each [...s.folders.map((f) => ["Folder", f] as const), ...s.calendars.map((f) => ["Calendar", f] as const), ...s.addressBooks.map((f) => ["Address book", f] as const)] as [what, item], i (i)}
                    <span class="desc shared-item">{what} “{item.name}”: {presetLabel(item.preset)}</span>
                  {/each}
                {/each}
                <span class="desc">The owner manages access; it appears in the folder pane under this account.</span>
                <span class="desc" data-shared-offline={a.id}>Offline mail uses the settings of {a.name}.</span>
              </div>
              {:else if tab === "subscription"}
                <div class="ad-sec">
                  <div class="ad-line">
                    <Icon name="calendar" />
                    <div>
                      <b>{a.host ?? "Calendar subscription"}</b>
                      <span class="desc">Read-only. The full address is kept in the system keychain.</span>
                    </div>
                  </div>
                  <div class="ad-f">
                    <span>Refresh</span>
                    <button type="button" data-refresh-subscription={a.id} title="Read the calendar again now" disabled={removing !== null || refreshingSub !== null} onclick={() => void refreshNow(a)}
                      >{refreshingSub === a.id ? "Refreshing…" : "Refresh now"}</button
                    >
                  </div>
                  <div class="ad-f">
                    <span>Address</span>
                    <button type="button" data-change-address={a.id} disabled={removing !== null || changingAddress === a.id} onclick={() => (changingAddress = a.id)}>Change address…</button>
                  </div>
                  {#if changingAddress === a.id && bridge}
                    <div class="sub-form change-address">
                      <SubscribeForm {bridge} change={a} onchanged={() => void addressChanged(a)} oncancel={() => (changingAddress = null)} />
                    </div>
                  {/if}
                </div>
              {/if}
            </div>
            {#snippet footer()}
              <button type="button" class="primary" data-details-done onclick={closeDetails}>Done</button>
            {/snippet}
          </Sheet>
        {/if}
        {#if accounts.length > 1}
          <p class="sr-only" id="grip-hint">Press Alt+Up or Alt+Down to move the account.</p>
          <p class="sr-only" role="status" data-order-note>{orderNote}</p>
        {/if}
        {#if passwordNote}
          <p class="desc password-note" role="status">{passwordNote}</p>
        {/if}
        {#if settingsNote}
          <p class="desc password-note" role="status" data-settings-note>{settingsNote}</p>
        {/if}
        {#if subscriptionNote}
          <p class="desc password-note" role="status" data-subscription-note>{subscriptionNote}</p>
        {/if}
        {#if changingSettings !== null && bridge}
          {@const target = accounts.find((x) => x.id === changingSettings)}
          {#if target}
            <ChangeAccountSettings
              {bridge}
              account={target}
              colour={accountColour(accounts, target.id)}
              initial={changePrefill}
              onsaved={() => void serverSettingsSaved(target)}
              onrepair={() => openRepair(target.id)}
              oncancel={closeServerSettings}
            />
          {/if}
        {/if}
        {#if repairing !== null && bridge}
          {@const target = accounts.find((x) => x.id === repairing)}
          {#if target}
            <RepairAccount
              {bridge}
              account={target}
              colour={accountColour(accounts, target.id)}
              onuse={(found) => openServerSettings(target.id, found)}
              onchange={() => openServerSettings(target.id)}
              onclose={closeRepair}
            />
          {/if}
        {/if}
        {#if mailAccounts.length > 1 && !hiddenControls.has("default-account")}
          <label class="picker">
            Send new messages from
            <select value={mailAccounts.find((a) => a.isDefault)?.id} onchange={(e) => void chooseDefault(Number(e.currentTarget.value))}>
              {#each mailAccounts as a (a.id)}
                <option value={a.id}>{a.name} ({a.username})</option>
              {/each}
            </select>
          </label>
        {/if}
      {:else if page === "general"}
        <h1>General</h1>
        <p class="lead">Changes apply right away.</p>
        <section class="section">
          <div class="row">
            <div class="text">
              <span class="label">Notify about new mail</span>
              <span class="desc">A system notification when new mail arrives in an Inbox.</span>
            </div>
            <Switch label="Notify about new mail" checked={notifications} onchange={(on) => void setNotifications(on)} />
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Undo send</span>
              <span class="desc">Hold each message for a moment after you press Send, so you can take it back. Off sends at once.</span>
            </div>
            <select
              aria-label="Undo send"
              value={String(prefs.undoSend)}
              onchange={(e) => setPref("undoSend", Number(e.currentTarget.value))}
            >
              {#each UNDO_SEND_CHOICES as n (n)}
                <option value={String(n)}>{n === 0 ? "Off" : `${n} seconds`}</option>
              {/each}
            </select>
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Spell-check language</span>
              <span class="desc">The language the composer checks your spelling in. System default lets the system choose.</span>
            </div>
            <select
              aria-label="Spell-check language"
              value={prefs.spellLanguage}
              onchange={(e) => setPref("spellLanguage", e.currentTarget.value)}
            >
              {#each SPELL_LANGUAGES as l (l.tag)}
                <option value={l.tag}>{l.label}</option>
              {/each}
            </select>
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Read receipts</span>
              <span class="desc">What to do when a sender asks to be told that you read a message.</span>
            </div>
            <select
              aria-label="Read receipts"
              value={prefs.readReceipts}
              onchange={(e) => setPref("readReceipts", e.currentTarget.value as Prefs["readReceipts"])}
            >
              <option value="ask">Always ask</option>
              <option value="never">Never send</option>
              <option value="always">Always send</option>
            </select>
          </div>
          {#if prefs.readReceipts === "always"}
            <div class="row">
              <div class="text">
                <span class="label">Also for senders outside my organization</span>
                <span class="desc">Otherwise only senders in your own domain get one without asking.</span>
              </div>
              <Switch
                label="Also for senders outside my organization"
                checked={prefs.receiptsOutside}
                onchange={(on) => setPref("receiptsOutside", on)}
              />
            </div>
          {/if}
          <div class="row">
            <div class="text">
              <span class="label">Follow-up reminders</span>
              <span class="desc">Today, Tomorrow, This week and Next week also remind you at 9:00 on the due date.</span>
            </div>
            <Switch label="Follow-up reminders" checked={prefs.followUpReminders} onchange={(on) => setPref("followUpReminders", on)} />
          </div>
        </section>
      {:else if page === "appearance"}
        <h1>Appearance</h1>
        <p class="lead">How nomailer looks. Changes apply right away.</p>
        <section class="section">
          <h2>Theme</h2>
          <div class="themes" role="radiogroup" aria-label="Theme">
            {#each [{ v: "system", l: "System" }, { v: "light", l: "Light" }, { v: "dark", l: "Dark" }] as const as t (t.v)}
              <button
                type="button"
                role="radio"
                class="theme"
                aria-checked={prefs.theme === t.v}
                onclick={() => setPref("theme", t.v)}
              >
                <span class="preview {t.v}" aria-hidden="true"></span>
                <span class="radio" aria-hidden="true"></span>{t.l}
              </button>
            {/each}
          </div>
        </section>
        <section class="section">
          <h2>Layout</h2>
          <div class="row">
            <div class="text">
              <span class="label">Text size</span>
              <span class="desc">The size of the text of messages you read and write. {IS_MAC ? "⌘" : "Ctrl"} + and {IS_MAC ? "⌘" : "Ctrl"} − change it too; {IS_MAC ? "⌘" : "Ctrl"} 0 resets it.</span>
            </div>
            <select aria-label="Text size" value={String(prefs.textZoom)} onchange={(e) => setPref("textZoom", Number(e.currentTarget.value))}>
              {#each ZOOM_STEPS as z (z)}
                <option value={String(z)}>{zoomLabel(z)}</option>
              {/each}
            </select>
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Density</span>
              <span class="desc">Comfortable adds a preview line to each message.</span>
            </div>
            <Segmented
              label="Density"
              value={prefs.density}
              options={[{ value: "compact", label: "Compact" }, { value: "comfortable", label: "Comfortable" }]}
              onchange={(v) => setPref("density", v)}
            />
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Reading pane</span>
              <span class="desc">Off shows one pane at a time, with a Back button.</span>
            </div>
            <Segmented
              label="Reading pane"
              value={prefs.readingPane}
              options={[{ value: "right", label: "Right" }, { value: "bottom", label: "Bottom" }, { value: "off", label: "Off" }]}
              onchange={(v) => setPref("readingPane", v)}
            />
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Mark as read</span>
              <span class="desc">When a message you open is marked as read.</span>
            </div>
            <select
              aria-label="Mark as read"
              value={String(prefs.markReadAfter)}
              onchange={(e) => setPref("markReadAfter", Number(e.currentTarget.value))}
            >
              {#each MARK_READ_CHOICES as n (n)}
                <option value={String(n)}>{n === 0 ? "Immediately" : n < 0 ? "Never" : n === 1 ? "After 1 second" : `After ${n} seconds`}</option>
              {/each}
            </select>
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Toolbar</span>
              <span class="desc">Simplified shows one row of smaller buttons.</span>
            </div>
            <Segmented
              label="Toolbar"
              value={prefs.commandBar}
              options={[{ value: "ribbon", label: "Classic toolbar" }, { value: "simplified", label: "Simplified" }]}
              onchange={(v) => setPref("commandBar", v)}
            />
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Show messages as conversations</span>
              <span class="desc">Group replies with the message they answer.</span>
            </div>
            <Switch label="Show messages as conversations" checked={prefs.conversations} onchange={(on) => setPref("conversations", on)} />
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Show sender images in the message list</span>
              <span class="desc">The sender's initials in a coloured circle.</span>
            </div>
            <Switch label="Show sender images in the message list" checked={prefs.senderImages} onchange={(on) => setPref("senderImages", on)} />
          </div>
        </section>
      {:else if page === "calendar"}
        <h1>Calendar</h1>
        <p class="lead">What the calendar shows. Changes apply right away, on this computer.</p>
        <section class="section">
          <h2>Work week</h2>
          <div class="row">
            <div class="text">
              <span class="label">Work days</span>
              <span class="desc">Other days are shaded in the day, week and month views.</span>
            </div>
            <div class="weekdays" role="group" aria-label="Work days">
              {#each WEEKDAYS as d (d.day)}
                <button
                  type="button"
                  class="weekday"
                  aria-pressed={calendarPrefs.workHours.days.includes(d.day)}
                  aria-label={d.long}
                  title={d.long}
                  onclick={() => toggleDay(d.day)}>{d.short}</button
                >
              {/each}
            </div>
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Work hours</span>
              <span class="desc">Hours outside them are shaded in the time grids.</span>
            </div>
            <div class="worktimes">
              <TimeField label="Work day starts" bind:value={workStart} onchange={setWorkTimes} />
              <span aria-hidden="true">to</span>
              <TimeField label="Work day ends" bind:value={workEnd} onchange={setWorkTimes} />
            </div>
          </div>
          {#if workHoursError}
            <p role="alert" class="error">{workHoursError}</p>
          {/if}
          <div class="row">
            <div class="text">
              <span class="label">Default work week</span>
              <span class="desc">Monday to Friday, 08:00 to 17:00.</span>
            </div>
            <button type="button" onclick={resetWorkHours}>Restore</button>
          </div>
        </section>
        <section class="section">
          <h2>View</h2>
          <div class="row">
            <div class="text">
              <span class="label">First day of the week</span>
              <span class="desc">Used by the calendar views and the date pickers.</span>
            </div>
            <select
              aria-label="First day of the week"
              value={String(calendarPrefs.weekStart)}
              onchange={(e) => {
                const day = WEEK_STARTS.find((w) => String(w.day) === e.currentTarget.value)?.day ?? 1;
                setWeekStart(day);
                saveCalendar({ ...calendarPrefs, weekStart: day });
              }}
            >
              {#each WEEK_STARTS as w (w.day)}
                <option value={String(w.day)}>{w.label}</option>
              {/each}
            </select>
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Show week numbers</span>
              <span class="desc">ISO 8601 numbers in the month view and the small calendar: the week that holds each row's Thursday.</span>
            </div>
            <Switch
              label="Show week numbers"
              checked={calendarPrefs.weekNumbers}
              onchange={(on) => saveCalendar({ ...calendarPrefs, weekNumbers: on })}
            />
          </div>
        </section>
      {:else if page === "contacts"}
        <h1>Contacts</h1>
        <p class="lead">How the contact list is ordered. Changes apply right away, on this computer.</p>
        <section class="section">
          <div class="row">
            <div class="text">
              <span class="label">Sort contacts by</span>
              <span class="desc">The A to Z index follows the order. A card without a last name is placed by its name.</span>
            </div>
            <Segmented
              label="Sort contacts by"
              value={contactSort}
              options={[{ value: "first", label: "First name" }, { value: "last", label: "Last name" }]}
              onchange={(v) => setContactSort(v)}
            />
          </div>
        </section>
      {:else if page === "signatures"}
        <div class="head">
          <div>
            <h1>Signatures</h1>
            <p class="lead">Each address has a signature for new messages, saved on the server, and one for replies and forwards.</p>
          </div>
          <button class="primary" disabled={!account} onclick={() => (editingSignatures = true)}>Edit signatures…</button>
        </div>
        {@render accountPicker()}
        {#if signatureState.error}
          <p class="notice note">Not saved: {signatureState.error}</p>
        {:else if signatureState.pending.length > 0}
          <p class="notice note">Saving to the server…</p>
        {/if}
        <section class="section">
          {#each identities as identity (identity.id)}
            <div class="row">
              <div class="text">
                <span class="label">{identity.name ?? identity.email}</span>
                <span class="desc">{identity.email}</span>
              </div>
              <span class="desc">{signatureSummary(identity)}</span>
            </div>
          {:else}
            <p class="row desc">{account ? "Loading…" : "Add an account first."}</p>
          {/each}
        </section>
      {:else if page === "templates"}
        <div class="head">
          <div>
            <h1>Templates</h1>
            <p class="lead">Messages and short pieces of text you use again. They are kept on the server, so every device and the web client have them.</p>
          </div>
          <div class="head-actions">
            <button disabled={!account} onclick={() => void importTemplates()}>Import…</button>
            <button disabled={!account} onclick={() => (editingTemplate = { kind: "quick-text", existing: null })}>New quick text…</button>
            <button class="primary" disabled={!account} onclick={() => (editingTemplate = { kind: "template", existing: null })}>New template…</button>
          </div>
        </div>
        {@render accountPicker()}
        {#if templatesState.error}
          <p class="notice note">
            Not saved: {templatesState.error}
            <button class="link" onclick={() => void act(async () => { await bridge!.dismissTemplateFailure(accountId!); await loadMail(); })}>Dismiss</button>
          </p>
        {:else if templatesState.pending.length > 0}
          <p class="notice note">Saving to the server…</p>
        {/if}
        {#if templateNote}
          <p class="notice note" role="status">{templateNote}</p>
        {/if}
        {#each [{ kind: "template", title: "Templates", hint: "Insert template, in the composer, adds the text, the subject and the recipients." }, { kind: "quick-text", title: "Quick text", hint: "Quick text is inserted at the cursor from a menu (Ctrl or Cmd+J) or by typing its trigger and a space." }] as group (group.kind)}
          <h2 class="group-title">{group.title}</h2>
          <section class="section" aria-label={group.title}>
            {#each ofKind(templatesState.templates, group.kind as TemplateKind) as item (item.id)}
              <div class="row" data-testid="template-row">
                <div class="text">
                  <span class="label">{item.name}{#if item.trigger} <kbd>{item.trigger}</kbd>{/if}</span>
                  <span class="desc">{item.kind === "template" && item.subject ? `${item.subject} — ` : ""}{preview(item.html, 90)}</span>
                </div>
                {#if templatesState.pending.includes(item.id)}<span class="desc">Saving…</span>{/if}
                {#if deletingTemplate === item.id}
                  <span class="desc">Delete it?</span>
                  <button class="danger" onclick={() => void removeTemplate(item.id)}>Delete</button>
                  <button onclick={() => (deletingTemplate = null)}>Keep</button>
                {:else}
                  <button onclick={() => (editingTemplate = { kind: item.kind, existing: item })}>Edit…</button>
                  <button onclick={() => void exportTemplate(item.id)}>Export…</button>
                  <button onclick={() => (deletingTemplate = item.id)}>Delete…</button>
                {/if}
              </div>
            {:else}
              <p class="row desc">{account ? "None yet." : "Add an account first."}</p>
            {/each}
          </section>
          <p class="hint">{group.hint}</p>
        {/each}
        <p class="hint">
          They are stored as messages in a folder named Templates on the server, which nomailer does not show with your mail. An account that keeps no mail on a server (POP3) keeps them on this computer only.
        </p>
      {:else if page === "auto-replies"}
        <div class="head">
          <div>
            <h1>Automatic replies</h1>
            <p class="lead">Replies the server sends while you are away, even when nomailer is closed.</p>
          </div>
          <button class="primary" disabled={!autoReplies?.supported} onclick={() => (editingAutoReplies = true)}>Change…</button>
        </div>
        {@render accountPicker()}
        {#if autoReplies === null}
          <p class="desc">{account ? "Loading…" : "Add an account first."}</p>
        {:else if !autoReplies.supported}
          <section class="section"><p class="row desc">This server does not support automatic replies.</p></section>
        {:else}
          {#if autoReplies.error}
            <p class="notice note">Not saved: {autoReplies.error}</p>
          {:else if autoReplies.pending}
            <p class="notice note">Saving to the server…</p>
          {/if}
          <section class="section">
            <div class="row">
              <div class="text">
                <span class="label">{autoReplies.enabled ? "On" : "Off"}</span>
                {#if autoReplies.enabled}<span class="desc">{replyWindow(autoReplies)}</span>{/if}
              </div>
            </div>
            {#if autoReplies.enabled && autoReplies.subject}
              <div class="row">
                <div class="text">
                  <span class="label">Subject</span>
                  <span class="desc">{autoReplies.subject}</span>
                </div>
              </div>
            {/if}
          </section>
        {/if}
      {:else if page === "categories"}
        <h1>Categories</h1>
        <p class="lead">Categories are kept on the messages, so they show on every device. The names and colours of this list are kept on this device.</p>
        {@render accountPicker()}
        {#if account}
          <CategoryList list={categoryList} onsave={saveCategories} />
        {:else}
          <p class="desc">Add an account first.</p>
        {/if}
      {:else if page === "rules"}
        <div class="head">
          <div>
            <h1>Rules</h1>
            <p class="lead">Rules run on the server, so they apply on every device, even when nomailer is closed.</p>
          </div>
          <button class="primary" disabled={!rulesState?.supported} onclick={() => (editingRules = true)}>
            {rulesState && rulesState.rules.length > 0 ? "Edit rules…" : "New rule…"}
          </button>
        </div>
        {@render accountPicker()}
        {#if rulesState === null}
          <p class="desc">{account ? "Loading…" : "Add an account first."}</p>
        {:else if !rulesState.supported}
          <section class="section"><p class="row desc">This server doesn't support rules.</p></section>
        {:else}
          {#if rulesState.error}
            <p class="notice note">Not saved: {rulesState.error}</p>
          {:else if rulesState.pending}
            <p class="notice note">Saving to the server…</p>
          {/if}
          {#if rulesState.foreign}
            <p class="notice note">Another program's rules ("{rulesState.foreign.name}") are active on the server. Saving rules here asks before replacing them.</p>
          {/if}
          <section class="section">
            {#each rulesState.rules as rule, i (i)}
              <div class="row">
                <div class="text">
                  <span class="label">{rule.name || "Untitled rule"}{rule.enabled ? "" : " (off)"}</span>
                  <span class="desc">{ruleSummary(rule)}</span>
                </div>
              </div>
            {:else}
              <p class="row desc">No rules yet.</p>
            {/each}
          </section>
          <p class="desc hint"><Icon name="info" size={14} />Rules run from top to bottom.</p>
          <section class="section" aria-labelledby="blocked-title">
            <h2 id="blocked-title">Blocked senders</h2>
            {#each rulesState.blocked as address (address)}
              <div class="row">
                <div class="text"><span class="label">{address}</span></div>
                <button onclick={() => void unblock(address)} disabled={rulesState.pending}>Unblock</button>
              </div>
            {:else}
              <p class="row desc">No blocked senders. Right-click a message and choose Block sender; their mail then goes to Junk.</p>
            {/each}
            {#if unblockError}<p class="notice note" role="alert">{unblockError}</p>{/if}
          </section>
        {/if}
      {:else if page === "notifications"}
        <h1>Notifications</h1>
        <p class="lead">What nomailer tells you about while you work in other apps.</p>
        <p class="notice note">The system decides whether notifications appear. If you do not see them, allow nomailer in the system's notification settings.</p>
        <section class="section">
          <h2>New mail</h2>
          <div class="row">
            <div class="text">
              <span class="label">Show a notification for new mail</span>
              <span class="desc">Choose the folders below; the Inbox is the default.</span>
            </div>
            <Switch label="Show a notification for new mail" checked={notifications} onchange={(on) => void setNotifications(on)} />
          </div>
          {#each notify.accounts as na (na.accountId)}
            {@const acct = accounts.find((a) => a.id === na.accountId)}
            <div class="row folders" role="group" aria-label="Folders that notify for {acct?.name ?? 'account'}">
              <div class="text">
                <span class="label">{acct?.name ?? "Account"}</span>
                <span class="desc">{acct?.username ?? ""}</span>
                <ul class="folder-list">
                  {#each na.folders as f (f.id)}
                    <li>
                      <label>
                        <input
                          type="checkbox"
                          checked={f.notify}
                          disabled={!notifications}
                          onchange={(e) => void toggleFolder(na.accountId, f.id, e.currentTarget.checked)}
                        />{f.name}
                      </label>
                    </li>
                  {/each}
                </ul>
              </div>
            </div>
          {:else}
            <p class="row desc">No accounts yet.</p>
          {/each}
        </section>
        <section class="section">
          <h2>Dock</h2>
          <div class="row">
            <div class="text">
              <span class="label">Show the unread count on the Dock icon</span>
              <span class="desc">Counts unread messages in every Inbox.</span>
            </div>
            <Switch label="Show the unread count on the Dock icon" checked={notify.dockBadge} onchange={(on) => void setDockBadge(on)} />
          </div>
        </section>
      {:else if page === "privacy"}
        <h1>Privacy</h1>
        <p class="lead">nomailer never tells senders when you open their messages.</p>
        <section class="section">
          <h2>Pictures</h2>
          <div class="row">
            <div class="text">
              <span class="label">Remote pictures in messages</span>
              <span class="desc"
                >Pictures loaded from the internet can tell the sender that you opened the message. They are loaded over HTTPS only, and never in
                Junk Email.</span
              >
            </div>
            <Segmented
              label="Remote pictures in messages"
              value={privacy.remoteImages}
              options={[{ value: "ask", label: "Ask" }, { value: "always", label: "Always show" }, { value: "block", label: "Never load" }]}
              onchange={(v) => void setPolicy(v)}
            />
          </div>
        </section>
        <section class="section">
          <h2>Trusted for pictures <span class="badge">{privacy.allowedSenders.length + privacy.allowedDomains.length}</span></h2>
          {#if privacy.remoteImages !== "ask"}
            <p class="row desc">
              {privacy.remoteImages === "block"
                ? "Pictures are never loaded, so this list is not used. Choose Ask to use it."
                : "Pictures are shown for every sender, so this list is not used."}
            </p>
          {/if}
          {#each privacy.allowedDomains as domain (domain)}
            <div class="row">
              <div class="text"><span class="label">@{domain}</span><span class="desc">Everyone at this domain</span></div>
              <button onclick={() => void removeDomain(domain)} aria-label="Remove @{domain}">Remove</button>
            </div>
          {/each}
          {#each privacy.allowedSenders as email (email)}
            <div class="row">
              <div class="text"><span class="label">{email}</span></div>
              <button onclick={() => void removeSender(email)} aria-label="Remove {email}">Remove</button>
            </div>
          {/each}
          {#if privacy.allowedSenders.length + privacy.allowedDomains.length === 0}
            <p class="row desc">Nobody yet. “Always from …” on a message adds its sender or domain.</p>
          {/if}
        </section>
      {:else if page === "import"}
        <div class="head">
          <div>
            <h1>Import data files</h1>
            <p class="lead">
              Copy mail, calendar items and contacts from an Outlook data file (.pst) into an account; calendars and contacts also come from .ics, .vcf and CSV files. The import runs in the background,
              can be stopped and resumes where it stopped.
            </p>
          </div>
          <button class="primary" disabled={mailAccounts.length === 0} onclick={() => (importing = true)}><Icon name="import" />Import a .pst file…</button>
        </div>
        <section class="section">
          <div class="row">
            <div class="text">
              <span class="label">Calendar or contacts from a file</span>
              <span class="desc">Add events from an .ics file, or contacts from a .vcf file or a CSV file (Outlook's contact export, for example).</span>
            </div>
            <button disabled={mailAccounts.length === 0} onclick={() => (importingFile = true)}>Import a file…</button>
          </div>
        </section>
      {:else if page === "diagnostics"}
        <h1>Diagnostics</h1>
        <p class="lead">Information that helps the maintainers find a problem.</p>
        <section class="section">
          <div class="row">
            <div class="text">
              <span class="label">Problem report</span>
              <span class="desc">A text file with versions, settings and recent log lines. You see it before it is saved; it holds no mail, addresses or passwords.</span>
            </div>
            <button onclick={() => (reporting = true)}>Save problem report…</button>
          </div>
        </section>
      {:else if page === "about"}
        <h1>About nomailer</h1>
        <p class="lead">An open-source client for mail, calendar and contacts, built on JMAP and licensed under Apache-2.0.</p>
        <section class="section">
          <div class="row">
            <div class="text">
              <span class="label">Core version</span>
              <span class="desc">{version}</span>
            </div>
          </div>
          {#if !hiddenControls.has("updates")}
          <div class="row">
            <div class="text">
              <span class="label">Updates</span>
              <span class="desc">
                {#if !updateState}
                  …
                {:else if !updateState.configured}
                  This build does not update itself. Download a new version from the project's release page.
                {:else if updateBusy === "installing"}
                  {progressText(updateProgress)} nomailer restarts when it is done.
                {:else if updateOffer}
                  Version {updateOffer.version} is available.
                {:else}
                  You have version {updateState.version}.
                {/if}
              </span>
            </div>
            {#if updateState?.configured}
              {#if updateOffer && updateBusy !== "installing"}
                <button class="primary" onclick={() => void installUpdate()}>Install and restart</button>
              {:else}
                <button disabled={updateBusy !== null} onclick={() => void checkForUpdate()}>
                  {updateBusy === "checking" ? "Checking…" : "Check for updates"}
                </button>
              {/if}
            {/if}
          </div>
          {#if updateOffer?.notes && updateBusy !== "installing"}
            <p class="row desc" aria-label="Release notes">{updateOffer.notes}</p>
          {/if}
          {#if updateNote}<p class="row desc" role="status">{updateNote}</p>{/if}
          {#if updateState?.configured && updateState.channels.length > 1}
            <div class="row">
              <div class="text">
                <span class="label">Update channel</span>
                <span class="desc">{channelNote(updateState.channel)}</span>
              </div>
              <Segmented
                label="Update channel"
                value={updateState.channel}
                options={CHANNELS.filter((c) => updateState!.channels.includes(c.value))}
                onchange={(v) => void chooseChannel(v)}
              />
            </div>
          {/if}
          {/if}
          {#if !hiddenControls.has("licences")}
          <div class="row">
            <div class="text">
              <span class="label">Open-source Licences</span>
              <span class="desc">The licences of the third-party software nomailer includes.</span>
            </div>
            <button onclick={() => void openLicences()}>Open-source Licences</button>
          </div>
          {#if licenceNote}<p class="row desc" role="status">{licenceNote}</p>{/if}
          {/if}
        </section>
        <p class="desc trademarks">{TRADEMARKS}</p>
      {/if}
    </main>
  {/if}
</div>

{#if editingSignatures}
  <Signatures
    {identities}
    progress={signatureState}
    {legacyNewOnly}
    onsave={saveSignatures}
    oncancel={() => (editingSignatures = false)}
    ondismiss={() => void act(async () => { await bridge!.dismissSignatureFailure(accountId!); await loadMail(); })}
  />
{/if}
{#if editingTemplate}
  <TemplateEditor
    kind={editingTemplate.kind}
    existing={editingTemplate.existing}
    onsave={saveTemplate}
    oncancel={() => (editingTemplate = null)}
  />
{/if}
{#if editingAutoReplies && autoReplies?.supported}
  <AutoReplies
    current={autoReplies}
    onsave={saveAutoReplies}
    oncancel={() => (editingAutoReplies = false)}
    ondismiss={() => void act(async () => { await bridge!.dismissAutoRepliesFailure(accountId!); await loadMail(); })}
  />
{/if}
{#if editingRules && rulesState?.supported}
  <Rules
    current={rulesState}
    onsave={saveRules}
    oncancel={() => (editingRules = false)}
    ondismiss={() => void act(async () => { await bridge!.dismissRulesFailure(accountId!); await loadMail(); })}
  />
{/if}
{#if reporting}
  <ProblemReport onclose={() => (reporting = false)} />
{/if}
{#if importing}
  <ImportPst accounts={mailAccounts} {accountId} onclose={() => (importing = false)} />
{/if}
{#if importingFile}
  <ImportFile accounts={mailAccounts} {accountId} onclose={() => (importingFile = false)} />
{/if}
{/snippet}

<style>
  .window {
    display: grid;
    grid-template-columns: 240px minmax(0, 1fr);
    grid-template-rows: var(--titlebar-h) minmax(0, 1fr);
    height: 100vh;
    background: var(--canvas);
  }
  /* The web client: the same pages in a modal dialog over the main view (card p4-08). */
  .settings-scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: grid;
    place-items: center;
    padding: var(--space-6);
    background: var(--backdrop);
  }
  .settings-dialog {
    width: min(1040px, 100%);
    height: min(760px, 100%);
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    outline: none;
  }
  .window.embedded {
    height: 100%;
  }
  .embedded-bar {
    position: relative;
  }
  .embedded-bar .close {
    position: absolute;
    top: 50%;
    right: var(--space-3);
    transform: translateY(-50%);
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: none;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--text-secondary);
  }
  .embedded-bar .close:hover {
    background: var(--surface-hover);
    color: var(--text);
  }
  @media (max-width: 720px) {
    .settings-scrim {
      padding: 0;
    }
    .settings-dialog {
      width: 100%;
      height: 100%;
      border: none;
      border-radius: 0;
    }
    .window.embedded {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: var(--titlebar-h) auto minmax(0, 1fr);
    }
    .window.embedded .nav {
      max-height: 40vh;
      border-right: none;
      border-bottom: 1px solid var(--line);
    }
  }
  .titlebar {
    grid-column: 1 / -1;
    display: grid;
    place-items: center;
    background: var(--rail);
    border-bottom: 1px solid var(--line);
    color: var(--text-secondary);
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
    user-select: none;
    -webkit-user-select: none;
  }
  .nav {
    overflow: auto;
    padding: var(--space-4) var(--space-3);
    background: var(--pane-folders);
    border-right: 1px solid var(--line);
  }
  .nav ul {
    list-style: none;
    margin: 0 0 var(--space-3);
    padding: 0;
  }
  .group {
    margin: var(--space-4) var(--space-3) var(--space-2);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .nav button {
    justify-content: flex-start;
    gap: var(--space-3);
    width: 100%;
    min-height: var(--nav-row-h);
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .nav button:hover {
    background: var(--surface-hover);
  }
  .nav button.active {
    background: var(--surface-selected);
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .nav button.active :global(.icon) {
    color: var(--accent);
  }
  /* One centred column of at most 760 px: at the default 1040 px it fills
     the page as in the mockup; a wider window adds space on both sides, not
     only on the right (F26). */
  .page {
    overflow: auto;
    padding: var(--space-7) max(var(--space-7), calc((100% - 760px) / 2));
  }
  .page > :global(*) {
    max-width: 760px;
  }
  .head-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-3);
  }
  .group-title {
    margin: var(--space-5) 0 var(--space-2);
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  .label kbd {
    margin-left: var(--space-2);
    font-size: var(--text-xs);
    font-weight: 400;
    color: var(--text-tertiary);
  }
  .head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-5);
  }
  h1 {
    margin: 0 0 var(--space-2);
    font-size: var(--text-2xl);
    font-weight: var(--weight-strong);
  }
  .lead {
    margin: 0 0 var(--space-5);
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  .section {
    margin-bottom: var(--space-5);
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: var(--shadow-1);
  }
  .section h2 {
    margin: 0;
    padding: var(--space-4) var(--space-5);
    border-bottom: 1px solid var(--line);
    font-size: var(--text-base);
    font-weight: var(--weight-strong);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    margin: 0;
    min-height: 44px;
    padding: var(--space-3) var(--space-5);
    font-size: var(--text-md);
  }
  .row + .row {
    border-top: 1px solid var(--line);
  }
  .text {
    display: grid;
    flex: 1;
    min-width: 0;
    gap: var(--space-1);
  }
  .label {
    color: var(--text);
  }
  .trademarks {
    margin-top: 16px;
    max-width: 640px;
  }
  .desc {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .password {
    align-items: flex-end;
  }
  .password input {
    max-width: 320px;
    margin: var(--space-1) 0;
  }
  .password .error {
    color: var(--danger);
  }
  .password-note {
    margin: var(--space-3) var(--space-1) 0;
  }
  .initial.coloured {
    background: var(--acct);
    color: var(--accent-text);
  }
  /* Settings, Accounts (D50, D51): one row per own account, at most one
     visible button besides the colour dot and "More actions", so that the
     row fits the window's minimum width; long names and addresses end in an
     ellipsis with the full text in a tooltip. */
  .account .text {
    grid-template-columns: minmax(0, 1fr);
  }
  .truncate {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name-line {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .name-line .badge {
    flex: none;
  }
  .actions {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--space-3);
  }
  .grip {
    flex: none;
    width: 20px;
    min-width: 20px;
    height: 28px;
    min-height: 28px;
    margin: 0 calc(-1 * var(--space-2));
    padding: 0;
    border: 0;
    background: none;
    box-shadow: none;
    color: var(--text-tertiary);
    cursor: grab;
  }
  .grip:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text-secondary);
  }
  .grip svg {
    fill: currentColor;
  }
  .more {
    width: var(--control-h);
    min-width: var(--control-h);
    padding: 0;
  }
  /* Settings, Accounts (card ux-64, D50, D51): one row of fixed height per own
     account, so that a drag never changes the list's size. The name opens the
     account's details sheet; long names and addresses end in an ellipsis with
     the full text in a tooltip. */
  .account {
    box-sizing: border-box;
    height: 56px;
    min-height: 56px;
    padding-top: 0;
    padding-bottom: 0;
    cursor: default;
    background: var(--surface);
  }
  .account:hover {
    background: var(--surface-hover);
  }
  .text.open {
    all: unset;
    display: grid;
    flex: 1;
    min-width: 0;
    box-sizing: border-box;
    gap: 1px;
    cursor: pointer;
    font-size: var(--text-md);
    color: var(--text);
  }
  .text.open:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    border-radius: var(--radius-sm);
  }
  .status-dot {
    display: inline-block;
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--success);
  }
  .status-dot.warn {
    background: var(--sun);
    box-shadow: 0 0 0 1px var(--sun-text);
  }
  .chev {
    display: grid;
    flex: none;
    color: var(--text-tertiary);
  }
  .account-gap {
    height: 52px;
    min-height: 0;
    margin: 2px 6px;
    padding: 0;
    border-top: 0 !important;
    border-radius: var(--radius-md);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  /* The account details sheet. */
  .initial.big {
    width: 40px;
    height: 40px;
    font-size: var(--text-md);
  }
  .ad-tabs {
    display: flex;
    gap: var(--space-1);
    margin: 0 calc(-1 * var(--space-6));
    padding: 0 var(--space-6);
    border-bottom: 1px solid var(--line);
  }
  .ad-tab {
    min-height: 0;
    padding: 9px 10px 8px;
    margin-bottom: -1px;
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
    font-size: var(--text-md);
  }
  .ad-tab[aria-selected="true"] {
    border-bottom-color: var(--accent);
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .ad-panel {
    height: 270px;
    box-sizing: border-box;
    overflow: auto;
    padding-top: var(--space-2);
  }
  .ad-line {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    padding: var(--space-1) 0;
    color: var(--text-secondary);
  }
  .ad-line > div {
    display: grid;
    gap: 2px;
  }
  .ad-line b {
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .ad-q {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .ad-danger {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    margin-top: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--danger);
    border-radius: var(--radius-md);
    background: var(--danger-soft);
  }
  .ad-danger > .text {
    flex: 1;
    display: grid;
    gap: 2px;
  }
  .ad-danger b {
    color: var(--danger);
    font-weight: var(--weight-strong);
  }
  .ad-danger .desc {
    color: var(--text-secondary);
  }
  .ad-sync {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding-top: var(--space-2);
    color: var(--text-secondary);
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  .ad-sec {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-3) 0;
    border-top: 1px solid var(--line);
  }
  .ad-sec:first-child {
    border-top: 0;
  }
  .ad-h {
    margin: 0;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.05em;
    text-transform: uppercase;
  }
  .ad-f {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    min-height: 30px;
    color: var(--text);
  }
  .ad-f > span:first-child {
    white-space: nowrap;
  }
  .ad-cols,
  .ad-btns {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
  }
  .colour-option {
    width: 22px;
    min-width: 22px;
    height: 22px;
    min-height: 22px;
    padding: 0;
    border: 2px solid transparent;
    border-radius: var(--radius-full);
    background: var(--c);
    background-clip: content-box;
    box-shadow: none;
  }
  .colour-option.ring {
    border-color: var(--text);
  }
  .colour-option:disabled {
    opacity: 0.5;
  }
  .danger-text {
    color: var(--danger);
  }
  .offline-mail .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    margin-top: var(--space-3);
    color: var(--text);
    font-size: var(--text-sm);
  }
  .offline-mail .tertiary {
    color: var(--text-tertiary);
  }
  .offline-mail .meter {
    display: block;
    height: 6px;
    margin: var(--space-2) 0;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .offline-mail .meter-fill {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .offline-mail .limit-notice {
    display: block;
    margin-top: var(--space-2);
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
    border: 0;
  }
  .initial {
    display: grid;
    place-items: center;
    width: var(--avatar);
    height: var(--avatar);
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-weight: var(--weight-strong);
    flex-shrink: 0;
  }
  .picker {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-bottom: var(--space-4);
    font-size: var(--text-md);
    white-space: nowrap;
  }
  /* A native select is as wide as its longest option; a long account name
     and address would push the page sideways at the window's minimum width. */
  .picker select {
    flex: 1;
    min-width: 0;
  }
  .note {
    margin: 0 0 var(--space-4);
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-md);
  }
  .hint {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .weekdays {
    display: flex;
    gap: var(--space-1);
  }
  .weekday {
    min-width: 2.75rem;
    padding-inline: var(--space-2);
  }
  .weekday[aria-pressed="true"] {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-text);
  }
  .worktimes {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--text-secondary);
  }
  .themes {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--space-4);
    padding: var(--space-5);
  }
  .theme {
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: center;
    justify-items: start;
    gap: var(--space-3) var(--space-3);
    min-height: 0;
    padding: var(--space-3);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: none;
  }
  .theme[aria-checked="true"],
  .theme[aria-checked="true"]:hover:not(:disabled) {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .preview {
    grid-column: 1 / -1;
    display: grid;
    grid-template-columns: 1fr 2fr;
    width: 100%;
    height: 64px;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
  }
  /* Previews show both themes whatever the current one is. */
  .preview.light {
    background: linear-gradient(90deg, var(--swatch-light-pane) 33%, var(--swatch-light-surface) 33%);
  }
  .preview.dark {
    background: linear-gradient(90deg, var(--swatch-dark-pane) 33%, var(--swatch-dark-surface) 33%);
  }
  .preview.system {
    background: linear-gradient(
      90deg,
      var(--swatch-light-pane) 17%,
      var(--swatch-light-surface) 17% 50%,
      var(--swatch-dark-pane) 50% 67%,
      var(--swatch-dark-surface) 67%
    );
  }
  .radio {
    width: 14px;
    height: 14px;
    box-sizing: border-box;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-full);
    background: var(--surface);
  }
  .theme[aria-checked="true"] .radio {
    border: 4px solid var(--accent);
  }
  .pad {
    padding: var(--space-7);
  }
  .search {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
    padding: 0 var(--space-3);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text-tertiary);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: none;
    box-shadow: none;
    padding: var(--space-2) 0;
    color: var(--text);
  }
  .search:focus-within {
    border-color: var(--accent);
  }
  .hits {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .hits button {
    display: grid;
    gap: 0;
    justify-items: start;
    padding: var(--space-2) var(--space-3);
  }
  .hit-within {
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }
  .none {
    padding: var(--space-3);
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .badge {
    display: inline-block;
    padding: 0 var(--space-2);
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-soft-text);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    vertical-align: middle;
  }
  .name {
    max-width: 320px;
  }
  .folders .folder-list {
    list-style: none;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-5);
    margin: var(--space-2) 0 0;
    padding: 0;
    color: var(--text);
    font-size: var(--text-md);
  }
  .folder-list label {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
