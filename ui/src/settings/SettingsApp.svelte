<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { isLinked, paneOrder, presetLabel, summaryText } from "../lib/sharing";
  import { reorderAt, startsRowDrag, trackRowDrag, type ReorderTarget } from "../lib/rowDrag";
  import { COLOUR_NAMES, accountColour, canHideAccount, ownAccounts, accountInitials, movedText, moveAccount, reordered } from "../lib/accounts";
  import SubscribeForm from "../lib/SubscribeForm.svelte";
  import DavForm from "../lib/DavForm.svelte";
  import AddKind, { type AddKindValue } from "../lib/AddKind.svelte";
  import { calendarOnly, hasMail, mailAccounts as withMail } from "../lib/subscriptions";
  import { davAddressOf, domainOf, mailChoices, offersPairing, pairOffers, pairedMail, pairedOf, serverSummary, serversEdited, withPairs, unpairNotes } from "../lib/dav";
  import UnpairDialog from "../lib/UnpairDialog.svelte";
  import {
    BridgeError,
    getBridge,
    type Account,
    type AutoReplies as AutoRepliesState,
    type AutoReplyFields,
    type CoreBridge,
    type Identity,
    type NotifySettings,
    type TraySettings,
    type Privacy,
    type LinkedSummary,
    type LocalMailStatus,
    type Mailbox,
    type DownloadSpeed,
    type OfflineMail,
    type Quota,
    type QuotaUnlimited,
    type RemoteImagesPolicy,
    type RuleEdit,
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
  import AutoReplies from "../lib/AutoReplies.svelte";
  import Icon, { type IconName } from "../lib/Icon.svelte";
  import ImportPst from "../lib/ImportPst.svelte";
  import ImportFile from "../lib/ImportFile.svelte";
  import ProblemReport from "../lib/ProblemReport.svelte";
  import TimeField from "../lib/TimeField.svelte";
  import Rules from "../lib/Rules.svelte";
  import RunRulesNow from "../lib/RunRulesNow.svelte";
  import AskDialog from "../lib/AskDialog.svelte";
  import HelpTip from "../lib/HelpTip.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Signatures from "../lib/Signatures.svelte";
  import TemplateEditor from "../lib/TemplateEditor.svelte";
  import { ofKind, preview } from "../lib/templates";
  import Switch from "../lib/Switch.svelte";
  import { GROUPS, filterRows, shortcutRows } from "../lib/shortcutsTable";
  import { loadPlacement } from "../lib/signature";
  import { replyModeOf, type SignatureChange } from "../lib/signatureContent";
  import { WHEN_OPENS_CHOICES, parseWhenOpens } from "../lib/openFolder";
  import { COMPOSE_SIZES, type ComposeFont } from "../lib/composeDefaults";
  import { FONT_FAMILIES } from "@nomailer/editor/format";
  import { TEXT_COLOURS } from "../lib/signatureContent";
  import { MARK_READ_CHOICES, SPELL_LANGUAGES, UNDO_SEND_CHOICES, refreshAppearance, savePref, type Prefs } from "../lib/prefs";
  import { ZOOM_STEPS, zoomLabel } from "../lib/textZoom";
  import { IS_MAC } from "../lib/shortcuts";
  import { colourIndex, setWeekStart } from "../calendar/dates";
  import { colourStyle } from "../calendar/colours";
  import PopList, { type PopGroup } from "../lib/PopList.svelte";
  import {
    calendarLabel,
    loadNewEventPrefs,
    newEventOrder,
    saveNewEventTarget,
    fallbackCalendar,
    unavailableText,
    type NewEventPrefs,
  } from "../calendar/newEvent";
  import { groupHead as davGroupHead } from "../lib/dav";
  import CategoryList from "../lib/CategoryList.svelte";
  import type { CalendarInfo, CategoryDef, DavDiscovery } from "../bridge";
  import DavOffer from "../lib/DavOffer.svelte";
  import { fileSize } from "../lib/format";
  import { messages } from "../lib/accountSettings";
  import { isLimited, quotaAdvice, quotaLineHelp, quotaStatusText } from "../lib/quota";
  import { loadQuotaLine, saveQuotaLine } from "../lib/quotaPref";
  import {
    LIMITS,
    SPEEDS,
    SPEED_NOTE,
    WINDOWS,
    limitNotice,
    searchIndexText,
    speedSummary,
    statusLine,
    usagePercent,
    usageText,
  } from "../lib/offlineMail";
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
  import {
    ARRIVAL_CAPTION,
    ARRIVAL_CAPTION_HELP,
    ARRIVAL_HELP,
    ARRIVAL_LINE,
    CHECKING_LINE,
    KEPT_TEXT,
    LOCAL_HELP,
    LOCAL_LINE,
    MISSING_FOOT,
    MISSING_HELP,
    MISSING_TITLE,
    keptConfirm,
    keptTitle,
    ruleSummary,
  } from "./summary";
  import { CHANNELS, channelNote, progressText } from "./updates";
  import { searchSettings } from "./search";
  import { rovingToolbar } from "../lib/roving";
  import { accountPageTarget, detailsTarget, passwordTarget, serverTarget } from "../lib/syncStatus";
  import { isSupportAddress, SUPPORT_ADDRESS_HINT } from "../lib/reportProblem";
  import AccountServer from "./AccountServer.svelte";
  import AccountServerOAuth from "./AccountServerOAuth.svelte";
  import { expiredReason, providerOf, signsInWithOAuth } from "../lib/oauthSignIn";
  import NewFolderDialog from "../lib/NewFolderDialog.svelte";
  import { folderNotFound, folderPath } from "../lib/popFolders";

  /** How often the mail pages read the state of a save from the store; a local query. */
  /** The trademark notice; the site footer, the docs and the README carry the same text. */
  const TRADEMARKS =
    "Microsoft, Outlook, Exchange, Microsoft 365 and Windows are trademarks of the Microsoft group of companies. Apple, Mac and macOS are trademarks of Apple Inc., registered in the U.S. and other countries and regions. Gmail is a trademark of Google LLC. Other names are trademarks of their respective owners. NoMailer is an independent project and is not affiliated with, sponsored or endorsed by any of them.";
  const POLL_MS = 3000;
  /** localStorage key: the account the mail pages show. A convenience only. */
  const ACCOUNT_KEY = "settingsAccount";

  type Page = SettingsPage | "general";

  let {
    embedded = false,
    initial = undefined,
    onclose = undefined,
    onchanged = undefined,
    onreportproblem = undefined,
  }: {
    /** Shown in a dialog of the main view (the web client) instead of a window of its own. */
    embedded?: boolean;
    /** The page to show; in a dialog, a new value switches to it. */
    initial?: SettingsPage;
    /** Closes the dialog. */
    onclose?: () => void;
    /** In a dialog, a change the main view must know about (in place of `settingsChanged`). */
    onchanged?: (topic: SettingsTopic) => void;
    /** In a dialog, Report a problem… (card ux-127): the main view opens it. */
    onreportproblem?: () => void;
  } = $props();

  const NAV: { group: string | null; items: { page: Page; label: string; icon: IconName }[] }[] = [
    {
      group: null,
      items: [
        { page: "accounts", label: "Accounts", icon: "user" },
        { page: "general", label: "General", icon: "sliders" },
        { page: "appearance", label: "Appearance", icon: "palette" },
        { page: "shortcuts", label: "Keyboard shortcuts", icon: "keyboard" },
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
        { page: "compose", label: "Compose", icon: "compose" },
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
        { page: "about", label: "About NoMailer", icon: "info" },
      ],
    },
    {
      group: "Advanced",
      items: [{ page: "outlook", label: "Moving from Outlook", icon: "import" }],
    },
  ];
  const PAGES = new Set<string>(NAV.flatMap((g) => g.items.map((i) => i.page)));

  function pageFromHash(): Page {
    const hash = window.location.hash.slice(1);
    if (passwordTarget(hash) !== null || serverTarget(hash) !== null || detailsTarget(hash) !== null || accountPageTarget(hash) !== null) return hash as Page;
    return PAGES.has(hash) || hash === "support" ? (hash as Page) : "accounts";
  }

  let bridge = $state<CoreBridge | null>(null);
  let startError = $state<string | null>(null);
  let shortcutQuery = $state("");
  const SHORTCUT_ROWS = shortcutRows();
  let page = $state<Page>(untrack(() => (embedded ? (initial ?? "accounts") : pageFromHash())));
  let accounts = $state<Account[]>([]);
  /** Diagnostics, Support contact (card ux-127): as stored, as typed, and why it was refused. */
  let supportStored = $state("");
  let supportDraft = $state("");
  let supportError = $state<string | null>(null);
  let supportInput = $state<HTMLInputElement | null>(null);
  /** What each mail account downloads for offline use and how far it has come (card ux-36, D49). */
  let offlineMail = $state<Record<number, OfflineMail>>({});
  /** Why the last change of an account's body window or limit failed. */
  let offlineError = $state<Record<number, string>>({});
  /** The mailbox quota of each account the server reports one for (card p4-15). */
  let quotas = $state<Record<number, Quota | QuotaUnlimited>>({});
  /** Whether each account's mailbox space shows in the folder pane; per installation, off by default (card ux-70). */
  let quotaLine = $state<Record<number, boolean>>({});
  /** Mail on this computer and held changes of each account (card ux-41, D51). */
  let locals = $state<Record<number, LocalMailStatus>>({});
  /** What others share with the user, by the account it comes through. */
  let shared = $state<Record<number, LinkedSummary[]>>({});
  let accountId = $state<number | null>(null);
  let error = $state<string | null>(null);
  let version = $state("");

  let prefs = $state<Prefs>(refreshAppearance());
  let notifications = $state(true);
  /** The tray icon (card ux-107, D102); null until read, and in a shell without one. */
  let tray = $state<TraySettings | null>(null);
  /** Where the icon lives, in the platform's words (Design Reference, tray-settings). */
  const trayWords = $derived(
    tray?.place === "notificationArea"
      ? { block: "Notification area", where: "the notification area", quit: "Quit from the notification area." }
      : tray?.place === "systemTray"
        ? { block: "System tray", where: "the system tray", quit: "Quit from the system tray." }
        : { block: "Menu bar", where: "the menu bar", quit: "Quit from the menu bar or with ⌘Q." },
  );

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

  // ---- New events go to (card ux-89) ----------------------------------------
  let newEventPrefs = $state<NewEventPrefs>(loadNewEventPrefs(() => localStorage));
  /** The writable and read-only calendars of every account that has some, in the calendar column's order. */
  let calendarChoices = $state<{ accountId: number; name: string; calendars: CalendarInfo[] }[]>([]);
  let calendarChoicesLoaded = $state(false);
  let newEventOpen = $state(false);
  /** "Open Office files in" (card ux-142). */
  const OFFICE_CHOICES = [
    { value: "nomailer", label: "NoMailer", detail: "Opens in a window of its own. View only." },
    { value: "system", label: "System default app", detail: "The app this computer uses for them." },
  ];
  let officeOpen = $state(false);
  let officeButton = $state<HTMLButtonElement | null>(null);
  const officeChoice = $derived(OFFICE_CHOICES.find((c) => c.value === prefs.officeFiles)?.label ?? "NoMailer");
  let newEventButton = $state<HTMLButtonElement | null>(null);
  const severalCalendarAccounts = $derived(calendarChoices.length > 1);
  const everyCalendar = $derived(calendarChoices.flatMap((g) => g.calendars));
  const writableChoices = $derived(
    calendarChoices
      .map((g) => ({ ...g, calendars: g.calendars.filter((c) => c.mayWrite) }))
      .filter((g) => g.calendars.length > 0),
  );
  const accountOfChoice = (id: number) => calendarChoices.find((g) => g.calendars.some((c) => c.id === id));
  /** Where a new event goes when neither the grid nor the choice decides: the app's own fallback. */
  const fallbackNow = $derived.by(() => {
    const defaultId = accounts.find((a) => a.isDefault)?.id ?? null;
    const c = fallbackCalendar(newEventOrder(calendarChoices.map((g) => ({ accountId: g.accountId, calendars: g.calendars })), defaultId));
    return c ? calendarLabel(c.name, severalCalendarAccounts ? (accountOfChoice(c.id)?.name ?? null) : null) : null;
  });
  const chosenCalendar = $derived(
    newEventPrefs.target.kind === "fixed" ? (everyCalendar.find((c) => c.id === (newEventPrefs.target as { id: number }).id && c.mayWrite) ?? null) : null,
  );
  /** The notice under the choice when the calendar it names is gone or can no longer be changed. */
  const newEventNotice = $derived(
    calendarChoicesLoaded && newEventPrefs.target.kind === "fixed" && chosenCalendar === null
      ? unavailableText(newEventPrefs.target.name, fallbackNow)
      : null,
  );
  const newEventLabel = $derived(
    newEventPrefs.target.kind === "last"
      ? "The calendar I used last"
      : chosenCalendar
        ? calendarLabel(chosenCalendar.name, severalCalendarAccounts ? (accountOfChoice(chosenCalendar.id)?.name ?? null) : null)
        : newEventPrefs.target.name,
  );
  const newEventGroups = $derived.by<PopGroup[]>(() => {
    const colourOf = (c: CalendarInfo) => colourStyle(c.color, colourIndex(everyCalendar.findIndex((x) => x.id === c.id)));
    return [
      { items: [{ value: "last", label: "The calendar I used last" }] },
      ...writableChoices.map((g, i) => ({
        heading: g.name,
        rule: i === 0,
        items: g.calendars.map((c) => ({
          value: String(c.id),
          label: c.name,
          swatch: colourOf(c),
          note: c.isDefault ? "Default on the server" : null,
        })),
      })),
    ];
  });
  async function loadCalendarChoices() {
    if (!bridge) return;
    try {
      const all = (await bridge.listAccounts()).filter((a) => a.calendar !== false && !calendarOnly(a));
      const read = await Promise.all(
        withPairs(paneOrder(all)).map(async (a) => ({
          accountId: a.id,
          name: davGroupHead(a, all).name,
          calendars: await bridge!.calendar.listCalendars(a.id).catch(() => [] as CalendarInfo[]),
        })),
      );
      calendarChoices = read.filter((g) => g.calendars.length > 0);
      calendarChoicesLoaded = true;
    } catch {
      // Without the list the choice is shown by its stored name only.
    }
  }
  $effect(() => {
    if (page === "calendar" && bridge) {
      newEventPrefs = loadNewEventPrefs(() => localStorage);
      void loadCalendarChoices();
    }
  });
  function chooseNewEvent(value: string) {
    newEventOpen = false;
    if (value === "last") newEventPrefs = { ...newEventPrefs, target: { kind: "last" } };
    else {
      const c = everyCalendar.find((x) => String(x.id) === value);
      if (!c) return;
      newEventPrefs = { ...newEventPrefs, target: { kind: "fixed", id: c.id, name: c.name } };
    }
    saveNewEventTarget(() => localStorage, newEventPrefs.target);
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
  /** The account whose details sheet is open (cards ux-64, ux-65). */
  let detailsFor = $state<number | null>(null);
  const detailsAccount = $derived(detailsFor === null ? undefined : accounts.find((x) => x.id === detailsFor));
  type DetailsTab = "general" | "server" | "sharing" | "subscription" | "dav" | "remove";
  /** The tab of the details sheet that is showing. */
  let detailsTab = $state<DetailsTab>("general");
  /** The tab last shown for each account in this window; the sheet opens on it again (card ux-65). */
  const lastTab: Record<number, DetailsTab> = {};
  /** What the Server tab says of the account: the type and host, found by reading its settings. */
  let serverLine = $state<{ id: number; text: string; note: string | null } | null>(null);
  /** The Server tab has changes that are not saved, or a confirmation step open (card ux-65). */
  let serverDirty = $state(false);
  /** The Server tab shows a confirmation step: the other tabs are off. */
  let serverLocked = $state(false);
  /** What the user asked for while the Server tab had changes: the unsaved bar shows until they choose. */
  let leaving = $state<(() => void) | null>(null);
  /**
   * Accounts that cannot sign in, and why: the main window's sign-in banner opened Settings for
   * one (the page `password-<id>`), or a sync failed with the kind `auth` while Settings was open.
   */
  let signInErrors = $state<Record<number, string>>({});
  /** The account whose Server tab was opened from a network error: its check takes the focus. */
  let checkFor = $state<number | null>(null);
  /** The tabs that apply to an account: a subscription has no server or sharing. */
  function detailsTabs(a: Account): { id: DetailsTab; label: string }[] {
    if (a.dav) return [{ id: "general", label: "General" }, { id: "dav", label: "Server" }, { id: "remove", label: "Remove" }];
    if (!hasMail(a)) return [{ id: "general", label: "General" }, { id: "subscription", label: "Subscription" }, { id: "remove", label: "Remove" }];
    const tabs: { id: DetailsTab; label: string }[] = [{ id: "general", label: "General" }, { id: "server", label: "Server" }];
    if (shared[a.id]) tabs.push({ id: "sharing", label: "Sharing" });
    tabs.push({ id: "remove", label: "Remove" });
    return tabs;
  }
  /** Shows a tab; leaving the Server tab with changes asks first, in the sheet's footer. */
  function selectTab(id: DetailsTab) {
    if (id === detailsTab) return;
    if (serverLocked) return;
    if (detailsTab === "server" && serverDirty) {
      leaving = () => (detailsTab = id);
      return;
    }
    detailsTab = id;
  }
  $effect(() => {
    if (detailsFor !== null) lastTab[detailsFor] = detailsTab;
  });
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
    selectTab(target.id);
    if (detailsTab === target.id) void focusAfter(`[data-details-tab="${target.id}"]`);
  }
  $effect(() => {
    const a = detailsAccount;
    if (!a || !bridge || !hasMail(a)) return;
    const id = a.id;
    bridge
      .accountSettings(id)
      .then(({ settings: c }) => {
        const label = c.kind === "jmap" ? "JMAP" : c.kind === "imap" ? "IMAP" : "POP3";
        serverLine = { id, text: label, note: null };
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

  let adding = $state(false);
  /** What Add account adds: a mail account or a calendar subscription (card l-01). */
  let addKind = $state<AddKindValue>("mail");
  /** The subscription whose address is being changed. */
  let changingAddress = $state<number | null>(null);
  /** A subscription being refreshed (Refresh now). */
  let refreshingSub = $state<number | null>(null);
  let subscriptionNote = $state<string | null>(null);
  /** A DAV account's new password while it is typed (card p5-15), and what came of saving it. */
  let davPassword = $state<{ id: number; text: string; busy: boolean; note: string | null; failed: boolean } | null>(null);

  async function saveDavPassword(a: Account) {
    const p = davPassword;
    if (!bridge || !p || p.id !== a.id || p.text === "" || p.busy) return;
    davPassword = { ...p, busy: true, note: null, failed: false };
    try {
      await bridge.updatePassword(a.id, p.text);
      // A password of its own: it no longer shares the mail account's (card p5-15).
      if (a.pairedSecret) await bridge.setDavSamePassword(a.id, false).catch(() => {});
      davOwnPassword = null;
      davPassword = { id: a.id, text: "", busy: false, note: "The new password was accepted and saved.", failed: false };
    } catch (e) {
      davPassword = { ...p, busy: false, note: e instanceof Error ? e.message : String(e), failed: true };
    }
  }

  /** The address typed after Change address… (card ux-68: the field in place, Save address in the footer). */
  let addressDraft = $state("");
  let addressError = $state<string | null>(null);
  let addressBusy = $state(false);
  /** The messages in the Outbox of the account whose Remove tab is showing. */
  let removingOutbox = $state<{ id: number; count: number } | null>(null);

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
    page === "signatures" || page === "templates" || page === "auto-replies" || page === "rules" || page === "categories" || page === "outlook",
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
    adding || detailsFor !== null || editingSignatures || editingTemplate !== null || editingAutoReplies ||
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
      tray = await b.getTraySettings().catch(() => null);
      supportStored = supportDraft = await b.supportContact().catch(() => "");
      await loadAccounts();
      await loadPrivacy();
      await loadNotify();
      updateState = await b.getUpdateState();
      stops.push(await b.onUpdateProgress((p) => (updateProgress = p)));
      stops.push(await b.onSettingsPage((p) => void show(p)));
      stops.push(await b.onSettingsChanged((topic) => void changed(topic)));
      stops.push(await b.onMailCoverage(() => offlineSoon()));
      // The main window sees sync errors; Settings marks an account that cannot sign in (card ux-65).
      stops.push(
        await b.onSyncError((event) => {
          if (event.error?.kind === "auth") signInErrors[event.accountId] = event.error.message;
          else if (event.error === null) delete signInErrors[event.accountId];
        }),
      );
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

  /** Stores the Support contact when the field is left; an address it refuses is kept in the field, not saved. */
  async function saveSupport() {
    const typed = supportDraft.trim();
    if (!bridge || typed === supportStored) {
      supportError = null;
      return;
    }
    if (typed !== "" && !isSupportAddress(typed)) {
      supportError = SUPPORT_ADDRESS_HINT;
      return;
    }
    try {
      await bridge.setSupportContact(typed);
      supportStored = supportDraft = typed;
      supportError = null;
    } catch (e) {
      supportError = errorText(e);
    }
  }

  function reportProblem() {
    if (embedded && onreportproblem) onreportproblem();
    else void bridge?.openReportProblem?.().catch((e: unknown) => (error = errorText(e)));
  }

  async function show(next: Page) {
    // "password-<id>": the account's details on Server, with the sign-in error and the password first (the sign-in banner).
    const target = passwordTarget(next);
    if (target !== null) {
      next = "accounts";
      const a = accounts.find((x) => x.id === target);
      if (a && hasMail(a)) {
        signInErrors[target] ??= signsInWithOAuth(a)
          ? expiredReason(a.signInProfile)
          : `The server refused the saved password for ${a.username}.`;
        openDetails(target, "server");
      }
    }
    // "server-<id>": the account's details on Server, its check first (a network error, ux-41).
    const server = serverTarget(next);
    if (server !== null) {
      next = "accounts";
      const a = accounts.find((x) => x.id === server);
      if (a && hasMail(a)) {
        checkFor = server;
        openDetails(server, "server");
      }
    }
    // "details-<id>": the account's details on General (the folder pane's mailbox space line, ux-71).
    const details = detailsTarget(next);
    if (details !== null) {
      next = "accounts";
      if (accounts.some((x) => x.id === details)) openDetails(details, "general");
    }
    // "rules-<id>", "auto-replies-<id>": the page for the main window's selected folder's account (D50).
    const mail = accountPageTarget(next);
    if (mail !== null) {
      next = mail.page;
      if (mailAccounts.some((a) => a.id === mail.accountId) && accountId !== mail.accountId) chooseAccount(mail.accountId);
    }
    // "support": Diagnostics with the Support contact field focused (card ux-127).
    const focusSupport = next === "support";
    if (focusSupport) next = "diagnostics";
    if (hiddenPages.has(next)) next = "accounts";
    page = next;
    if (focusSupport) void tick().then(() => supportInput?.focus());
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

  /** Opens the details sheet of an account: on Server while it cannot sign in, else on the tab last shown. */
  function openDetails(id: number, tab?: DetailsTab) {
    const a = accounts.find((x) => x.id === id);
    if (!a) return;
    if (detailsFor !== null && detailsFor !== id) {
      // Another account's sheet with changes on its Server tab asks first.
      if (detailsTab === "server" && serverDirty) {
        leaving = () => {
          closeNow();
          openDetails(id, tab);
        };
        return;
      }
      closeNow();
    }
    nameDraft = a.name;
    detailsTab = tab ?? (signInErrors[id] !== undefined && hasMail(a) ? "server" : (lastTab[id] ?? "general"));
    leaving = null;
    speedOpen = false;
    detailsFor = id;
  }

  /** Done, Escape or the close button: with changes on the Server tab, the unsaved bar asks first. */
  function requestClose() {
    if (detailsTab === "server" && serverDirty) {
      leaving = closeNow;
      return;
    }
    closeNow();
  }

  function closeNow() {
    const id = detailsFor;
    detailsFor = null;
    leaving = null;
    checkFor = null;
    changingAddress = null;
    serverDirty = false;
    serverLocked = false;
    pairDraft = null;
    unpairAsk = null;
    pairingOffer = null;
    if (id !== null) void focusAfter(`[data-open-details="${id}"]`);
  }

  /** The unsaved bar: the changes were discarded or saved, so what the user asked for goes on. */
  function proceed() {
    const go = leaving;
    leaving = null;
    serverDirty = false;
    go?.();
  }

  /** A click on a row opens its details; the grip keeps its own clicks. */
  function rowClick(e: MouseEvent, a: Account) {
    if ((e.target as HTMLElement).closest("button:not(.open)")) return;
    openDetails(a.id);
  }

  /** A press anywhere on a row but its buttons can start a reorder, as on the grip. */
  function rowPress(e: PointerEvent, a: Account) {
    if ((e.target as HTMLElement).closest("button:not(.open)") || accounts.length < 2) return;
    gripPress(e, a);
  }

  /** Alt+Up and Alt+Down on a row move the account, as on its grip. */
  function rowKey(e: KeyboardEvent, a: Account) {
    if (!e.altKey || e.metaKey || e.ctrlKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    void moveBy(a, e.key === "ArrowUp" ? -1 : 1, "data-open-details");
  }

  /**
   * What the dot of a row says. The Settings window does not see sync errors (the main window
   * does), so the dot reports what it can read here: a stored quota that is full and changes held
   * for a switched mailbox that were not made.
   */
  function attention(a: Account): { level: "ok" | "warn" | "err"; text: string; short?: string } {
    if (signInErrors[a.id] !== undefined) return { level: "err", text: `Can't sign in · ${signInErrors[a.id]}`, short: "Can't sign in" };
    if (a.sendingOff) return { level: "warn", text: "Can't send · Sending is turned off by your organization", short: "Can't send" };
    if (isFull(quotas[a.id])) return { level: "warn", text: "The mailbox is full" };
    if ((locals[a.id]?.heldDropped ?? 0) > 0) return { level: "warn", text: "Some changes were not made; open the details" };
    return { level: "ok", text: "No problems reported" };
  }

  /** The Server tab saved new settings or a password: the account list is read again, and the main window told. */
  async function serverSaved(a: Account) {
    delete signInErrors[a.id];
    await loadAccounts();
    if (embedded) onchanged?.("accounts");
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

  function startAddress(a: Account) {
    addressDraft = "";
    addressError = null;
    subscriptionNote = null;
    changingAddress = a.id;
    void focusAfter("#ad-sub-address");
  }

  function cancelAddress(a: Account) {
    changingAddress = null;
    addressError = null;
    void focusAfter(`[data-change-address="${a.id}"]`);
  }

  /** Save address: the shell fetches the new address first and keeps it only if it is a calendar. */
  async function saveAddress(a: Account) {
    const typed = addressDraft.trim();
    if (!bridge || addressBusy || typed === "") return;
    addressBusy = true;
    addressError = null;
    try {
      await bridge.changeSubscriptionAddress(a.id, typed);
      await addressChanged(a);
    } catch (e) {
      addressError = errorText(e);
    } finally {
      addressBusy = false;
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
  /** Shows or hides an account in the folder pane (card ux-42, D88): a local preference, stored at once and read back. */
  async function setInPane(id: number, inPane: boolean) {
    await act(async () => {
      await bridge!.setAccountInPane(id, inPane);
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
   * row or its handle) and says where it went. */
  async function moveBy(a: Account, by: -1 | 1, refocus: string) {
    // A paired calendars and contacts account follows its mail account and is not moved by itself.
    if (pairedMail(a, accounts) !== null) return;
    const ids = accounts.filter((x) => pairedMail(x, accounts) === null).map((x) => x.id);
    const next = moveAccount(ids, a.id, by);
    if (next.every((id, i) => id === ids[i])) return;
    await orderAccounts(next.flatMap((id) => [id, ...accounts.filter((p) => p.pairedWith === id).map((p) => p.id)]));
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
  let draggingAccount = $state<number | null>(null);
  let dropAccountBefore = $state<number | null | undefined>(undefined);
  /**
   * The rows as shown. While one is dragged, its copy floats with the pointer and the row is
   * replaced by a gap of the same height at the place it would take, so the other rows keep their
   * size (card ux-64).
   */
  const slots = $derived.by((): ({ gap: false; account: Account } | { gap: true })[] => {
    // A paired calendars and contacts account follows its mail account (card p5-15, `settings-acct-sheet-list-dav`).
    const ordered = withPairs(accounts);
    if (draggingAccount === null) return ordered.map((account) => ({ gap: false, account }));
    const at = ordered.findIndex((x) => x.id === draggingAccount);
    if (at < 0) return ordered.map((account) => ({ gap: false, account }));
    const others = ordered.filter((x) => x.id !== draggingAccount && x.pairedWith !== draggingAccount);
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
    if (!startsRowDrag(e) || detailsFor !== null) return;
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

  /** The Advanced disclosure of Offline mail: folded each time a sheet opens (card perf-07). */
  let speedOpen = $state(false);

  async function changeSpeed(a: Account, speed: DownloadSpeed) {
    if (!bridge) return;
    const o = offlineMail[a.id];
    // Shown at once; read again from the store below.
    if (o) offlineMail[a.id] = { ...o, speed };
    try {
      await bridge.setDownloadSpeed(a.id, speed);
      delete offlineError[a.id];
    } catch (e) {
      offlineError[a.id] = errorText(e);
    }
    await loadOffline();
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

  /** A stored quota that is full (not "no limit", which has no usage). */
  function isFull(q: Quota | QuotaUnlimited | undefined): boolean {
    return q !== undefined && isLimited(q) && q.level === "full";
  }

  function setQuotaLine(id: number, on: boolean) {
    quotaLine[id] = on;
    saveQuotaLine(() => localStorage, id, on);
    // The main window reads the value from localStorage (a storage event) for the ring in the folder pane header.
    void notifyChanged("mail");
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
    const read: Record<number, Quota | QuotaUnlimited> = {};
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
    quotaLine = Object.fromEntries(accounts.map((a) => [a.id, loadQuotaLine(() => localStorage, a.id)]));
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

  /** One field of the font of new messages, or of replies and forwards (card ux-93). */
  function setComposeFont(which: "new" | "reply", change: Partial<ComposeFont>) {
    if (which === "new") {
      setPref("composeFont", { ...prefs.composeFont, ...change });
      return;
    }
    // Changing any field of replies and forwards gives them a font of their own.
    const base = prefs.replyOwn ? prefs.replyFont : prefs.composeFont;
    setPref("replyFont", { ...base, ...change });
    setPref("replyOwn", true);
  }

  /** The look of the sample on white paper. */
  function sampleStyle(font: ComposeFont): string {
    return `font-family: ${font.family ?? "var(--font-ui)"}; font-size: ${font.size}pt; color: ${font.colour ?? "#222"}`;
  }

  async function setTray(shown: boolean, details: boolean) {
    await act(async () => {
      await bridge!.setTraySettings(shown, details);
      tray = await bridge!.getTraySettings();
    });
  }

  async function setNotifications(on: boolean) {
    await act(async () => {
      await bridge!.setNotifications(on);
      notifications = on;
      await notifyChanged("notifications");
    });
  }

  // ---- accounts -------------------------------------------------------------

  // The Remove tab says how many messages of the Outbox would not be sent.
  $effect(() => {
    const a = detailsAccount;
    if (!a || detailsTab !== "remove" || !bridge || !hasMail(a)) return;
    const id = a.id;
    bridge
      .listOutbox(id)
      .then((list) => (removingOutbox = { id, count: list.length }))
      .catch(() => (removingOutbox = null));
  });

  /** The account the default moves to when `a`, the default, is removed: the next in the list, top to bottom. */
  function nextDefault(a: Account): Account | null {
    if (!a.isDefault || !hasMail(a)) return null;
    return accounts.find((x) => x.id !== a.id && hasMail(x)) ?? null;
  }

  /** "Remove …" in the Remove tab: the account goes, the sheet closes, the next row takes the focus. */
  /** Also remove the paired calendars and contacts (card p5-15, `settings-acct-sheet-remove-paired`); ticked by default. */
  let removePaired = $state(true);

  async function remove(gone: Account) {
    if (!bridge) return;
    const at = accounts.findIndex((x) => x.id === gone.id);
    const paired = removePaired ? pairedOf(gone.id, accounts) : null;
    await act(async () => {
      await bridge!.removeAccount(gone.id);
      if (paired) await bridge!.removeAccount(paired.id);
      removePaired = true;
      detailsFor = null;
      leaving = null;
      serverDirty = false;
      serverLocked = false;
      delete signInErrors[gone.id];
      await loadAccounts();
      if (embedded) onchanged?.("accounts");
      const next = accounts[Math.min(at, accounts.length - 1)];
      void focusAfter(next ? `[data-open-details="${next.id}"]` : "[data-add-account]");
    });
  }

  async function added(account?: Account) {
    adding = false;
    addKind = "mail";
    await loadAccounts();
    // The desktop shell tells its windows itself; a dialog tells the main view.
    if (embedded) onchanged?.("accounts");
    const fresh = account ? accounts.find((a) => a.id === account.id) : undefined;
    if (fresh) void lookForPair(fresh);
  }

  /**
   * After a mail account whose server has no calendars or contacts was
   * added, looks for them in the background (card p5-15, D83; no password is
   * sent) and offers them in `settings-dav-found` when found. Nothing is
   * shown when none are found or the address is Google's (Q4 of the design
   * notes: Google needs OAuth). The offer is made once, right after adding;
   * Not now leaves Find calendars and contacts in Account details.
   */
  async function lookForPair(a: Account) {
    if (!bridge?.offersDav || !offersPairing(a) || pairedOf(a.id, accounts)) return;
    const found = await bridge.discoverDav(a.username, null).catch(() => null);
    if (found?.status !== "found" || pairedOf(a.id, accounts)) return;
    davOffer = { mail: a, found };
  }

  /** Find calendars and contacts in a mail account's General tab (card p5-15, `settings-acct-sheet-general-dav-find`). */
  let davFind = $state<{ id: number; phase: "searching" | "found" | "none" | "google" | "error"; found?: DavDiscovery; text?: string } | null>(null);
  let davFindRun = 0;

  async function findPair(a: Account) {
    if (!bridge) return;
    const mine = ++davFindRun;
    davFind = { id: a.id, phase: "searching" };
    try {
      const found = await bridge.discoverDav(a.username, null);
      if (mine !== davFindRun) return;
      davFind = { id: a.id, phase: found.status, found };
    } catch (e) {
      if (mine !== davFindRun) return;
      davFind = { id: a.id, phase: "error", text: e instanceof Error ? e.message : String(e) };
    }
  }

  function cancelFind() {
    davFindRun++;
    davFind = null;
  }

  /** What a paired account offers, for its row in the mail account's General tab. */
  function davGroups(a: Account): string {
    const cal = !!a.dav?.calendars;
    const card = !!a.dav?.contacts;
    return cal && card ? "Calendars, contacts" : cal ? "Calendars" : "Contacts";
  }

  /** Open… on the paired account: its own sheet, on Server when it cannot sign in. */
  function openPaired(p: Account) {
    openDetails(p.id, attention(p).level === "err" ? "dav" : "general");
  }

  /**
   * The pairing chosen in a calendars and contacts account's General tab
   * before Save (card ux-82, `settings-acct-sheet-dav-pair`), and what a
   * save said.
   */
  let pairDraft = $state<{ id: number; mail: number | null; same: boolean; busy: boolean; error: string | null } | null>(null);
  /** The confirmation of `settings-acct-sheet-dav-unpair`, while it is open. */
  let unpairAsk = $state<{ id: number } | null>(null);

  function pairOf(a: Account) {
    return pairDraft?.id === a.id ? pairDraft : { id: a.id, mail: a.pairedWith ?? null, same: !!a.pairedSecret, busy: false, error: null };
  }

  function pairEdited(a: Account): boolean {
    const d = pairOf(a);
    return d.mail !== (a.pairedWith ?? null) || (d.mail !== null && d.same !== !!a.pairedSecret);
  }

  function choosePairing(a: Account, mail: number | null) {
    // Another mail account starts with its own password kept; the current one with what is in use.
    const same = mail !== null && mail === (a.pairedWith ?? null) && !!a.pairedSecret;
    pairDraft = { id: a.id, mail, same, busy: false, error: null };
  }

  async function savePairing(a: Account, confirmed = false) {
    const d = pairOf(a);
    if (!bridge || d.busy || !pairEdited(a)) return;
    if (d.mail === null && !confirmed && pairedMail(a, accounts) && unpairNotes(a, accounts).asks) {
      unpairAsk = { id: a.id };
      return;
    }
    const mail = d.mail === null ? null : (accounts.find((m) => m.id === d.mail) ?? null);
    const same = mail !== null && d.same && mail.signIn !== "oauth";
    pairDraft = { ...d, busy: true, error: null };
    try {
      await bridge.setDavPairing(a.id, d.mail, same);
      pairDraft = null;
      unpairAsk = null;
      await loadAccounts();
      if (embedded) onchanged?.("accounts");
    } catch (e) {
      const refused = e instanceof BridgeError && e.kind === "auth";
      const text = refused && mail
        ? `${a.host ?? "The server"} didn't accept the password of ${mail.name}. Clear the box to keep this account's own password.`
        : e instanceof Error ? e.message : String(e);
      pairDraft = { ...d, busy: false, error: text };
    }
  }

  /** Pair on a mail account's General tab (`settings-acct-sheet-general-dav-offer`): at once, keeping the account's own password. */
  let pairingOffer = $state<{ id: number; error: string | null } | null>(null);
  async function pairOffered(mail: Account, dav: Account) {
    if (!bridge || pairingOffer?.id === dav.id) return;
    pairingOffer = { id: dav.id, error: null };
    try {
      await bridge.setDavPairing(dav.id, mail.id, false);
      pairingOffer = null;
      await loadAccounts();
      if (embedded) onchanged?.("accounts");
      // The offer is gone: the focus goes to the paired account that took its place.
      void focusAfter(`[data-open-paired="${dav.id}"]`);
    } catch (e) {
      pairingOffer = { id: dav.id, error: e instanceof Error ? e.message : String(e) };
    }
  }

  /** Change… beside "Paired with" in the Server tab: the General tab, at the choice. */
  function changePairing() {
    selectTab("general");
    void focusAfter("#ad-dav-paired");
  }

  function pairAccRemove(a: Account): Account | null {
    return pairedOf(a.id, accounts);
  }

  /** The servers of a DAV account as edited in its Server tab (card p5-15, `settings-acct-sheet-dav`), and what a test or Repair said. */
  let davEdit = $state<{ id: number; calendars: string; contacts: string; busy: boolean; note: string | null; failed: boolean } | null>(null);

  function davDraft(a: Account) {
    return davEdit?.id === a.id ? davEdit : { id: a.id, calendars: a.dav?.calendars ?? "", contacts: a.dav?.contacts ?? "", busy: false, note: null, failed: false };
  }

  function davEdited(a: Account): boolean {
    const d = davDraft(a);
    return !!a.dav && serversEdited(a.dav, d);
  }

  /** Test, or Save: the shell signs in at the servers as typed with the stored password, and saves only when they answer. */
  async function testDavServers(a: Account, save: boolean) {
    if (!bridge) return;
    const d = davDraft(a);
    if (d.busy) return;
    davEdit = { ...d, busy: true, note: null, failed: false };
    try {
      await bridge.changeDavServers(a.id, d.calendars.trim() || null, d.contacts.trim() || null, save);
      if (save) {
        await loadAccounts();
        const saved = accounts.find((x) => x.id === a.id);
        davEdit = { id: a.id, calendars: saved?.dav?.calendars ?? "", contacts: saved?.dav?.contacts ?? "", busy: false, note: "The servers were saved.", failed: false };
      } else {
        davEdit = { ...d, busy: false, note: "Both servers answered with your password.", failed: false };
      }
    } catch (e) {
      davEdit = { ...d, busy: false, note: e instanceof Error ? e.message : String(e), failed: true };
    }
  }

  /** Check against published settings: fills the form when the servers moved; Test and Save stay the user's. */
  async function repairDavServers(a: Account) {
    if (!bridge) return;
    const d = davDraft(a);
    davEdit = { ...d, busy: true, note: null, failed: false };
    try {
      const r = await bridge.repairDav(a.id);
      davEdit = r.changed
        ? { ...d, calendars: r.calendars ?? "", contacts: r.contacts ?? "", busy: false, note: "The address now publishes other servers. They are filled in below; test and save them.", failed: false }
        : { ...d, busy: false, note: "The servers match what the address publishes.", failed: false };
    } catch (e) {
      davEdit = { ...d, busy: false, note: e instanceof Error ? e.message : String(e), failed: true };
    }
  }

  /** "Same password as …" cleared on a paired account: the password field shows; saving a new one ends the sharing. */
  let davOwnPassword = $state<number | null>(null);

  /** Enter a server address…: Add account › Calendars and contacts. */
  function addDavByHand() {
    closeNow();
    addKind = "dav";
    adding = true;
  }

  /** The pairing offer shown after a mail account was added (card p5-15). */
  let davOffer = $state<{ mail: Account; found: DavDiscovery } | null>(null);

  async function pairAdded() {
    davOffer = null;
    await loadAccounts();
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
  /** Run rules now is open (card p5-14). */
  let runningRules = $state(false);
  /** "Delete these rules" asks first (card p5-14). */
  let deletingKept = $state(false);
  let keptError = $state<string | null>(null);

  async function execLocalRules(blocks: number[], folder: string, subfolders: boolean, run: boolean) {
    return bridge!.runLocalRules(accountId!, blocks, folder, subfolders, run);
  }

  /** Deletes the rules kept on this computer after the server began to keep rules (card p5-14, D82). */
  async function deleteKept() {
    if (!bridge || accountId === null) return;
    keptError = null;
    try {
      await bridge.deleteKeptRules(accountId);
      deletingKept = false;
      await loadMail();
    } catch (e) {
      keptError = errorText(e);
      deletingKept = false;
    }
  }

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

  /** Saves the dialog's rules; a conflict keeps the dialog open to show it (D72). */
  async function saveRules(base: string, expected: string | null, rows: RuleEdit[], replaceReserved: boolean) {
    if (!bridge || accountId === null) return null;
    const answer = await bridge.setRules(accountId, base, expected, rows, replaceReserved);
    if (answer.conflict) return answer.conflict;
    editingRules = false;
    await mailSaved();
    return null;
  }

  async function reloadRules() {
    if (!bridge || accountId === null) return null;
    const fresh = await bridge.getRules(accountId);
    return fresh;
  }

  /** "New folder…" in a local rule's folder list (card p6-03): the dialog, and what it resolves with. */
  let ruleFolder = $state<{ mailboxes: Mailbox[]; resolve: (path: string | null) => void } | null>(null);

  async function newRuleFolder(): Promise<string | null> {
    if (!bridge || accountId === null) return null;
    const mailboxes = await bridge.listMailboxes(accountId);
    return new Promise((resolve) => (ruleFolder = { mailboxes, resolve }));
  }

  function cancelRuleFolder() {
    const open = ruleFolder;
    ruleFolder = null;
    open?.resolve(null);
  }

  /** Creates the folder through the queue; the rule's list then has it, and it is chosen. */
  async function createRuleFolder(name: string, parentId: number | null) {
    if (!bridge || accountId === null || !ruleFolder) return;
    const open = ruleFolder;
    const made = await bridge.createMailbox(accountId, name, parentId);
    const fresh = await bridge.getRules(accountId);
    if (rulesState) rulesState = { ...rulesState, folders: fresh.folders, folderRoles: fresh.folderRoles, folderSeparator: fresh.folderSeparator };
    ruleFolder = null;
    open.resolve(folderPath([...open.mailboxes, made], made.id, fresh.folderSeparator ?? "/"));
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
      if (!updateOffer) updateNote = "NoMailer is up to date.";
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
                : "The mail accounts, calendars and contacts, and calendar subscriptions on this computer. Passwords and calendar addresses are kept in the system keychain."}
            </p>
          </div>
          <button class="primary" data-add-account onclick={() => (adding = true)}><Icon name="plus" />Add account…</button>
        </div>
        {#if adding && bridge}
          {#snippet kindSwitch()}
            <AddKind
              value={addKind}
              offersDav={bridge?.offersDav ?? false}
              offersSubscriptions={bridge?.offersSubscriptions ?? false}
              onchange={(v) => (addKind = v)}
            />
          {/snippet}
          {#if addKind === "dav"}
            <DavForm {bridge} {accounts} lead={kindSwitch} onadded={() => void added()} oncancel={cancelAdd} onsubscribe={() => (addKind = "subscription")} />
          {:else if addKind === "subscription"}
            <Sheet icon="calendar" step="Add account · calendar subscription" title="Subscribe to a calendar" onclose={cancelAdd}>
              {@render kindSwitch()}
              <SubscribeForm {bridge} sheet onadded={() => void added()} oncancel={cancelAdd} />
            </Sheet>
          {:else}
            <AddAccount {bridge} sheet lead={kindSwitch} onadded={(a) => void added(a)} oncancel={cancelAdd} />
          {/if}
        {/if}
        <section class="section accounts" class:several={accounts.length > 1} data-reorder-group="accounts">
          {#each slots as slot (slot.gap ? "gap" : slot.account.id)}
            {#if slot.gap}
              <div class="row account-gap" data-drop-gap aria-hidden="true"></div>
            {:else}
              {@const a = slot.account}
              {@const several = accounts.length > 1}
              {@const colour = accountColour(accounts, a.id)}
              {@const health = attention(a)}
              {@const nested = pairedMail(a, accounts) !== null}
              <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events (the name is a button that opens the details and takes Alt+Up and Alt+Down; so does the handle) -->
              <div
                class="row account"
                class:nested
                data-account-row={a.id}
                data-reorder={nested ? undefined : a.id}
                data-paired-row={nested ? a.pairedWith : undefined}
                onclick={(e) => rowClick(e, a)}
                onpointerdown={(e) => {
                  if (!nested) rowPress(e, a);
                }}
              >
                {#if several && !nested}
                  <button
                    type="button"
                    class="grip"
                    data-grip={a.id}
                    aria-label="Reorder {a.name}"
                    aria-describedby="grip-hint"
                    title="Drag to reorder, or press Alt+Up or Alt+Down"
                    onkeydown={(e) => gripKey(e, a)}
                    onpointerdown={(e) => gripPress(e, a)}
                    ><svg viewBox="0 0 10 16" width="10" height="16" aria-hidden="true"
                      >{#each [3, 8, 13] as y (y)}<circle cx="3" cy={y} r="1.3" /><circle cx="7" cy={y} r="1.3" />{/each}</svg
                    ></button
                  >
                {/if}
                <span class="initial" class:coloured={colour !== null} class:dav={!!a.dav} style={colour === null ? "" : `--acct: var(--cal-${colour});`} aria-hidden="true"
                  >{#if a.dav}<Icon name="calendar" size={14} />{:else}{accountInitials(a)}{/if}</span
                >
                <button
                  type="button"
                  class="text open"
                  data-open-details={a.id}
                  aria-label="{a.name}, {health.text}. Open account details"
                  aria-describedby={several ? "grip-hint" : undefined}
                  aria-haspopup="dialog"
                  onkeydown={(e) => rowKey(e, a)}
                >
                  <span class="label name-line"
                    ><span class="truncate" title={a.name}>{a.name}</span>{#if a.isDefault && several}<span class="badge">Default</span>{/if}</span
                  >
                  {#if hasMail(a)}
                    <span class="desc truncate" title={a.username}>{a.username}</span>
                  {:else if nested}
                    <span class="desc truncate" data-subscription-row={a.id}>{a.host ?? ""}</span>
                  {:else}
                    <span class="desc truncate" data-subscription-row={a.id}
                      >{calendarOnly(a) ? "Calendar subscription" : "Calendars and contacts"}{a.host ? ` · ${a.host}` : ""}</span
                    >
                  {/if}
                </button>
                {#if health.short}<span class="status-line {health.level}" data-status-line={a.id}>{health.short}</span>{/if}
                <span class="status-dot {health.level}" data-sync-dot={health.level} role="img" aria-label={health.text} title={health.text}></span>
                <span class="chev" aria-hidden="true"><Icon name="chevronRight" /></span>
              </div>
            {/if}
          {:else}
            <p class="row desc">No accounts yet.</p>
          {/each}
        </section>
        {#if davOffer && bridge}
          <DavOffer {bridge} mail={davOffer.mail} found={davOffer.found} mode="sheet" onadded={() => void pairAdded()} onnotnow={() => (davOffer = null)} />
        {/if}
        {#if detailsAccount}
          {@const a = detailsAccount}
          {@const qs = quotas[a.id]}
          {@const q = qs && isLimited(qs) ? qs : undefined}
          {@const several = accounts.length > 1}
          {@const colour = accountColour(accounts, a.id)}
          {@const health = attention(a)}
          {@const mail = hasMail(a)}
          {@const tabList = detailsTabs(a)}
          {@const tab = tabList.some((t) => t.id === detailsTab) ? detailsTab : "general"}
          {@const line = serverLine?.id === a.id ? serverLine.text : null}
          {@const nextDef = nextDefault(a)}
          <Sheet
            label="Account details"
            title={a.name}
            hint={mail ? `${a.username}${line ? ` · ${line}` : ""}` : `${calendarOnly(a) ? "Calendar subscription" : "Calendars and contacts"}${a.host ? ` · ${a.host}` : ""}`}
            size="l"
            panel
            onclose={requestClose}
          >
            {#snippet lead()}
              <span class="initial big" class:coloured={colour !== null} class:dav={!!a.dav} style={colour === null ? "" : `--acct: var(--cal-${colour});`} aria-hidden="true"
                >{#if a.dav}<Icon name="calendar" size={18} />{:else}{accountInitials(a)}{/if}</span
              >
            {/snippet}
            {#snippet status()}
              <span class="ad-sync {health.level}" data-details-sync={health.level}
                >{#if a.isDefault && several && mail}<span class="badge">Default</span>{/if}<span class="status-dot {health.level}"></span>{health.short ?? health.text}</span
              >
            {/snippet}
            {#snippet tabs()}
              <div class="ad-tabs" role="tablist" aria-label="Account details" tabindex="-1" onkeydown={(e) => tabKey(e, tabList)}>
                {#each tabList as t (t.id)}
                  <button
                    type="button"
                    role="tab"
                    id="ad-tab-{t.id}"
                    class="ad-tab"
                    class:rm={t.id === "remove"}
                    data-details-tab={t.id}
                    aria-selected={tab === t.id}
                    aria-controls="ad-panel"
                    tabindex={tab === t.id ? 0 : -1}
                    disabled={serverLocked && t.id !== tab}
                    onclick={() => selectTab(t.id)}>{t.label}</button
                  >
                {/each}
              </div>
            {/snippet}
            <div class="ad-panel" id="ad-panel" role="tabpanel" aria-labelledby="ad-tab-{tab}">
              {#if tab === "server" && bridge && signsInWithOAuth(a)}
                <AccountServerOAuth
                  {bridge}
                  account={a}
                  signInError={signInErrors[a.id] ?? null}
                  onsigned={() => void serverSaved(a)}
                  ondone={requestClose}
                />
              {:else if tab === "server" && bridge}
                <AccountServer
                  {bridge}
                  account={a}
                  paired={accounts.find((x) => x.pairedWith === a.id && x.pairedSecret) ?? null}
                  canChange={!hiddenControls.has("account-settings")}
                  signInError={signInErrors[a.id] ?? null}
                  focusCheck={checkFor === a.id}
                  leaving={leaving !== null}
                  bind:dirty={serverDirty}
                  bind:locked={serverLocked}
                  onstay={() => (leaving = null)}
                  onproceed={proceed}
                  onsaved={() => void serverSaved(a)}
                  onpassword={() => void serverSaved(a)}
                  ondone={requestClose}
                />
              {:else}
                <div class="as-body">
                  <div class="as-scroll">
                    {#if tab === "general"}
                      <!-- The form pattern of the sheet, with the Offline mail group folded in (card ux-70, settings-acct-sheet-general). -->
                      {@const o = mail ? offlineMail[a.id] : undefined}
                      {@const l = locals[a.id]}
                      {@const pairAcc = mail ? pairedOf(a.id, accounts) : null}
                      <div class="af" data-general-form={a.id}>
                        <div class="af-g">
                          <label class="af-l" for="ad-name">Name</label>
                          <div class="af-c">
                            <input
                              id="ad-name"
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
                          </div>
                          {#if colour !== null}
                            <div class="af-l" id="ad-colour-label">Colour</div>
                            <div class="af-c">
                              <div class="af-v ad-cols" role="group" aria-label="Colour of {a.name}">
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
                                    onclick={() => void chooseColour(a.id, k + 1)}
                                  ></button>
                                {/each}
                              </div>
                            </div>
                          {/if}
                          {#if mail && several && !hiddenControls.has("default-account")}
                            <div class="af-l">Default account</div>
                            <div class="af-c">
                              {#if a.isDefault}
                                <span class="af-v"><span class="badge">Default</span>New messages are sent from this account.</span>
                              {:else}
                                <span class="af-v"
                                  ><button type="button" data-set-default={a.id} onclick={() => void chooseDefault(a.id)}>Set as default</button></span
                                >
                              {/if}
                            </div>
                          {/if}
                        </div>
                        {#if a.dav && bridge}
                          <!-- Card ux-82: settings-acct-sheet-dav-pair. -->
                          {@const pd = pairOf(a)}
                          {@const choices = mailChoices(davAddressOf(a), accounts)}
                          {@const chosen = pd.mail === null ? null : (accounts.find((m) => m.id === pd.mail) ?? null)}
                          {@const changed = pd.mail !== null && pd.mail !== (a.pairedWith ?? null)}
                          <div class="af-g" role="group" aria-label="Mail account, {a.name}" data-dav-pairing={a.id}>
                            <div class="af-h">Mail account</div>
                            <label class="af-l" for="ad-dav-paired">Paired with</label>
                            <div class="af-c">
                              <select
                                id="ad-dav-paired"
                                class="pe-sel"
                                value={pd.mail === null ? "" : String(pd.mail)}
                                disabled={pd.busy}
                                onchange={(e) => choosePairing(a, e.currentTarget.value === "" ? null : Number(e.currentTarget.value))}
                                data-dav-paired-select
                              >
                                <option value="">None (separate account)</option>
                                {#each choices as c (c.account.id)}
                                  <option value={String(c.account.id)}>{c.account.name} · {c.account.username}</option>
                                {/each}
                              </select>
                              {#if chosen && changed}
                                <div class="pe-box" data-dav-pair-effects>
                                  <b>When you save</b>
                                  <ul>
                                    <li>It moves under {chosen.name} in Accounts, Calendar and Contacts.</li>
                                    <li>It takes the colour of {chosen.name}. Each calendar keeps its own colour.</li>
                                    <li>Meeting invitations from its calendars are sent from {chosen.username} through {chosen.name}.</li>
                                  </ul>
                                </div>
                              {/if}
                              {#if chosen && chosen.signIn !== "oauth"}
                                <label class="af-v opt pe-chk"
                                  ><input
                                    type="checkbox"
                                    checked={pd.same}
                                    disabled={pd.busy}
                                    onchange={(e) => (pairDraft = { ...pd, same: e.currentTarget.checked, error: null })}
                                    data-dav-pair-same
                                  /><span
                                    >Use the same password as {chosen.name}<small
                                      >{pd.same
                                        ? `NoMailer tries it on ${a.host ?? "the server"} before saving.`
                                        : "Off: this account keeps its own saved password."}</small
                                    ></span
                                  ></label
                                >
                              {/if}
                              {#if pd.error}
                                <span class="af-help error" role="alert" data-dav-pair-error>{pd.error}</span>
                              {/if}
                            </div>
                          </div>
                        {/if}
                        {#if mail && bridge?.offersDav && (pairAcc || offersPairing(a) || pairOffers(a, accounts).length > 0)}
                          <!-- Card p5-15, slice 3: settings-acct-sheet-general-dav and settings-acct-sheet-general-dav-find. -->
                          {@const f = davFind?.id === a.id ? davFind : null}
                          <div class="af-g" role="group" aria-label="Calendars and contacts, {a.name}" data-dav-pair-group={a.id}>
                            <div class="af-h">Calendars and contacts</div>
                            <div class="af-l">Paired account</div>
                            <div class="af-c">
                              {#if pairAcc}
                                {@const ph = attention(pairAcc)}
                                <div class="dv-pair" data-dav-paired-account={pairAcc.id}>
                                  <Icon name="calendar" />
                                  <div>
                                    <b>{pairAcc.host ?? pairAcc.name}</b>
                                    <small><span class="status-dot {ph.level}" aria-hidden="true"></span>{davGroups(pairAcc)} · {ph.level === "err" ? "Can't sign in" : ph.text}</small>
                                  </div>
                                  <button type="button" data-open-paired={pairAcc.id} onclick={() => openPaired(pairAcc)}>Open…</button>
                                </div>
                                <span class="af-help"
                                  >{pairAcc.pairedSecret ? "Uses the same password as this account. " : ""}Calendars and address books appear under {a.name} in Calendar and Contacts.</span
                                >
                              {:else if pairOffers(a, accounts).length > 0}
                                <!-- Card ux-82: settings-acct-sheet-general-dav-offer. -->
                                {#each pairOffers(a, accounts) as o (o.id)}
                                  {@const po = pairingOffer?.id === o.id ? pairingOffer : null}
                                  <div class="pe-off" data-dav-pair-offer={o.id}>
                                    <Icon name="link" />
                                    <div>
                                      <b>{o.host ?? o.name} has the same address</b>
                                      <small
                                        >Added separately as {o.name}. Pair it to show its calendars and contacts under {a.name} and send invitations through {a.name}.</small
                                      >
                                    </div>
                                    <button type="button" class="sm" disabled={po !== null && po.error === null} onclick={() => void pairOffered(a, o)}>Pair</button>
                                  </div>
                                  {#if po?.error}<span class="af-help error" role="alert">{po.error}</span>{/if}
                                {/each}
                                <span class="af-help">Its password stays as it is. You can unpair it later in its own details.</span>
                              {:else if f?.phase === "found" && f.found && bridge}
                                <DavOffer
                                  {bridge}
                                  mail={a}
                                  found={f.found}
                                  mode="inline"
                                  onadded={() => {
                                    davFind = null;
                                    void pairAdded();
                                  }}
                                  onnotnow={() => (davFind = null)}
                                />
                              {:else}
                                <span class="af-v"
                                  ><button type="button" data-find-dav={a.id} disabled={f?.phase === "searching"} onclick={() => void findPair(a)}
                                    ><Icon name="search" />Find calendars and contacts</button
                                  ></span
                                >
                                {#if f?.phase === "searching"}
                                  <p class="dv-none" role="status" data-dav-find="searching">
                                    <span class="spin-icon" aria-hidden="true"><Icon name="sync" size={13} /></span><span
                                      >Looking for calendars and contacts… <button type="button" class="link" onclick={cancelFind}>Cancel</button></span
                                    >
                                  </p>
                                {:else if f?.phase === "none"}
                                  <p class="dv-none" role="status" data-dav-find="none">
                                    <Icon name="info" size={13} /><span
                                      >{f.found?.domain ?? domainOf(a.username)} offers no calendars or contacts. Checked just now.
                                      <button type="button" class="link" onclick={addDavByHand}>Enter a server address…</button></span
                                    >
                                  </p>
                                {:else if f?.phase === "google"}
                                  <p class="dv-none" role="status" data-dav-find="google">
                                    <Icon name="info" size={13} /><span
                                      >Google calendars need Sign in with Google, which NoMailer doesn't offer yet. You can still show a Google calendar, read-only, by
                                      subscribing to its secret address.</span
                                    >
                                  </p>
                                {:else if f?.phase === "error"}
                                  <p class="dv-none err" role="alert" data-dav-find="error"><Icon name="info" size={13} /><span>{f.text}</span></p>
                                {/if}
                              {/if}
                            </div>
                          </div>
                        {/if}
                        {#if mail}
                          <div class="af-g" role="group" aria-label="Mailbox, {a.name}">
                            <div class="af-h">Mailbox</div>
                            <div class="af-l">Space on the server</div>
                            <div class="af-c">
                              {#if q}
                                <span class="af-v" data-quota-account={a.id} data-quota={q.level}>
                                  <span
                                    class="af-meter"
                                    role="progressbar"
                                    aria-label="Space used on the server"
                                    aria-valuemin="0"
                                    aria-valuemax="100"
                                    aria-valuenow={q.percent}><span style:width="{q.percent}%"></span></span
                                  >
                                  <span class="quota">{fileSize(q.used)} of {fileSize(q.limit)} ({q.percent}%)</span>
                                </span>
                                {#if quotaAdvice(q)}
                                  <span class="af-help" class:error={q.level === "full"}>{quotaAdvice(q)}</span>
                                {/if}
                              {:else}
                                <span class="af-v" data-quota-account={a.id} data-quota={qs ? "unlimited" : "none"}>{quotaStatusText(qs)}</span>
                              {/if}
                            </div>
                            <div class="af-l">Folder pane</div>
                            <div class="af-c">
                              {#if a.parentId == null && ownAccounts(accounts).length >= 2}
                                <span class="af-choice" data-show-in-pane={a.id}>
                                  <Switch
                                    label="Show in folder pane"
                                    checked={a.inPane !== false}
                                    disabled={a.inPane !== false && !canHideAccount(accounts, a.id)}
                                    onchange={(on) => void setInPane(a.id, on)}
                                  />Show in folder pane
                                </span>
                                <span class="af-help">Off hides it from the folder pane only. It still syncs, counts in All Inboxes and keeps its icon on the rail.</span>
                              {/if}
                              <span class="af-choice">
                                <Switch
                                  label="Show mailbox space in the folder pane"
                                  checked={q !== undefined && quotaLine[a.id] !== false}
                                  disabled={q === undefined}
                                  onchange={(on) => setQuotaLine(a.id, on)}
                                />Show mailbox space in the folder pane
                              </span>
                              {#if quotaLineHelp(qs)}
                                <span class="af-help" data-quota-line-help={a.id}>{quotaLineHelp(qs)}</span>
                              {/if}
                            </div>
                            {#if l}
                              {#if l.count > 0}
                                <div class="af-l">On this computer</div>
                                <div class="af-c">
                                  <span class="af-v" data-local-mail={a.id}
                                    >{messages(l.count)}, {fileSize(l.bytes)}. Only on this Mac.{l.uploadPending ? " Uploaded to the server after the next sync." : ""}</span
                                  >
                                </div>
                              {/if}
                              {#if l.heldWaiting > 0}
                                <div class="af-l">Held changes</div>
                                <div class="af-c">
                                  <span class="af-v" data-held-waiting={a.id}
                                    >{l.heldWaiting === 1 ? "One change waits" : `${l.heldWaiting} changes wait`} for {l.heldWaiting === 1 ? "its message" : "their messages"} to download from the new server.</span
                                  >
                                </div>
                              {/if}
                              {#if l.heldDropped > 0}
                                <div class="af-l">Changes not made</div>
                                <div class="af-c">
                                  <span class="af-v" data-held-dropped={a.id}
                                    >{l.heldDropped === 1 ? "One change was" : `${l.heldDropped} changes were`} not made: the {l.heldDropped === 1 ? "message is" : "messages are"} not on the new server.
                                    <button type="button" onclick={() => void dismissDropped(a.id)}>Dismiss</button></span
                                  >
                                </div>
                              {/if}
                            {/if}
                          </div>
                        {/if}
                        {#if o}
                          {@const pct = usagePercent(o)}
                          {@const notice = limitNotice(o)}
                          <div class="af-g" data-offline-mail={a.id} role="group" aria-label="Offline mail, {a.name}">
                            <div class="af-h">Offline mail</div>
                            {#if o.kind === "downloads"}
                              <div class="af-l">Messages</div>
                              <div class="af-c">
                                <span class="af-v">All mail is kept on this computer</span>
                                <span class="af-help">POP3 downloads every message, so there is no download window or storage limit.</span>
                              </div>
                            {:else}
                              <label class="af-l" for="ad-offline-window">Message contents</label>
                              <div class="af-c">
                                <select
                                  id="ad-offline-window"
                                  data-offline-window={a.id}
                                  value={String(o.windowMonths)}
                                  onchange={(e) => void changePolicy(a, Number(e.currentTarget.value), o.cacheMb)}
                                >
                                  {#each WINDOWS as w (w.months)}
                                    <option value={String(w.months)}>{w.label}</option>
                                  {/each}
                                </select>
                                <span class="af-help">Older messages are downloaded when you open them. The message list always shows all mail.</span>
                              </div>
                              <label class="af-l" for="ad-offline-limit">Storage limit</label>
                              <div class="af-c">
                                <span class="af-v">
                                  <select
                                    id="ad-offline-limit"
                                    data-offline-limit={a.id}
                                    value={o.cacheMb === null ? "none" : String(o.cacheMb)}
                                    onchange={(e) => {
                                      const v = e.currentTarget.value;
                                      void changePolicy(a, o.windowMonths, v === "none" ? null : Number(v));
                                    }}
                                  >
                                    {#each LIMITS as lim (lim.mb)}
                                      <option value={lim.mb === null ? "none" : String(lim.mb)}>{lim.label}</option>
                                    {/each}
                                  </select>
                                  {#if pct !== null}
                                    <span
                                      class="af-meter"
                                      role="progressbar"
                                      aria-label="Storage used"
                                      aria-valuemin="0"
                                      aria-valuemax="100"
                                      aria-valuenow={pct}><span style:width="{pct}%"></span></span
                                    >
                                  {/if}
                                  <span data-offline-usage={a.id}>{usageText(o)}</span>
                                </span>
                                <span class="af-help" data-offline-index={a.id}>{searchIndexText(o)}</span>
                              </div>
                              <div class="af-l">Message list</div>
                              <div class="af-c">
                                <span class="af-v" data-offline-status={a.id} role="status">{statusLine(o)}</span>
                              </div>
                              {#if notice}
                                <div></div>
                                <div class="af-c">
                                  <span class="notice note limit-notice" data-offline-notice={a.id}
                                    >{notice}
                                    <button type="button" class="link" onclick={() => raiseLimit(a.id)}>Raise limit</button></span
                                  >
                                </div>
                              {/if}
                              {#if offlineError[a.id]}
                                <div></div>
                                <div class="af-c"><span class="af-help error" role="alert">{offlineError[a.id]}</span></div>
                              {/if}
                              <!-- Download speed under Advanced, folded each time the sheet opens (card perf-07, settings-offline-speed). -->
                              {@const summary = speedSummary(o.speed)}
                              <button
                                type="button"
                                class="sp-disc"
                                aria-expanded={speedOpen}
                                data-offline-advanced={a.id}
                                onclick={() => (speedOpen = !speedOpen)}
                                ><Icon name="chevronRight" size={12} />Advanced{#if !speedOpen && summary}<span
                                    class="sp-sum">{summary}</span
                                  >{/if}</button
                              >
                              {#if speedOpen}
                                <div class="af-l" id="ad-offline-speed">Download speed</div>
                                <div class="af-c">
                                  <div class="sp-list" role="radiogroup" aria-labelledby="ad-offline-speed" data-offline-speed={a.id}>
                                    {#each SPEEDS as sp (sp.speed)}
                                      <label class="sp-r">
                                        <input
                                          type="radio"
                                          name="ad-offline-speed-{a.id}"
                                          value={sp.speed}
                                          checked={o.speed === sp.speed}
                                          onchange={() => void changeSpeed(a, sp.speed)}
                                        />
                                        <span class="sp-t"><span>{sp.label}</span><small>{sp.description}</small></span>
                                      </label>
                                    {/each}
                                  </div>
                                  <span class="af-help" data-offline-speed-note={a.id}>{SPEED_NOTE}</span>
                                </div>
                              {/if}
                            {/if}
                          </div>
                        {/if}
                      </div>
                    {:else if tab === "sharing"}
                      <!-- The form pattern of the sheet (card ux-68, settings-acct-sheet-sharing). -->
                      <div class="af" data-shared-with-me={a.id}>
                        <div class="af-g">
                          <div class="af-h">Shared with you</div>
                          {#each shared[a.id] ?? [] as s (s.accountId)}
                            <div class="af-l">{s.folders.length > 0 ? "Mailbox" : "Shared by"}</div>
                            <div class="af-c">
                              <span class="af-v" data-shared-owner
                                ><span><strong>{s.name}</strong>{s.ownerEmail && s.ownerEmail !== s.name ? ` · ${s.ownerEmail}` : ""}</span></span
                              >
                              <span class="af-help">{summaryText(s)}</span>
                            </div>
                            {#each [...s.folders.map((f) => ["Folder", f] as const), ...s.calendars.map((f) => ["Calendar", f] as const), ...s.addressBooks.map((f) => ["Address book", f] as const)] as [what, item], i (i)}
                              <div class="af-l">{what} “{item.name}”</div>
                              <div class="af-c"><span class="af-v shared-item">{presetLabel(item.preset)}</span></div>
                            {/each}
                          {/each}
                          <div></div>
                          <div class="af-c">
                            <span class="af-help" data-shared-offline={a.id}
                              >The owner manages access. It appears in the folder pane under this account, and Offline mail uses the settings of {a.name}.</span
                            >
                          </div>
                        </div>
                      </div>
                    {:else if tab === "dav" && a.dav}
                      <!-- Card p5-15, slices 1 and 3 (settings-acct-sheet-dav). -->
                      {@const dav = a.dav}
                      {@const pw = davPassword?.id === a.id ? davPassword : null}
                      {@const d = davDraft(a)}
                      {@const pm = pairedMail(a, accounts)}
                      {@const shared = !!pm && !!a.pairedSecret && davOwnPassword !== a.id}
                      <div class="dav-sum" data-dav-summary={a.id}>
                        <Icon name="globe" />
                        <div><b>CalDAV and CardDAV · {a.host}</b><small>{serverSummary(dav, domainOf(dav.address))}</small></div>
                        <button type="button" data-dav-repair={a.id} disabled={d.busy} onclick={() => void repairDavServers(a)}
                          ><Icon name="sync" size={14} />Check against published settings</button
                        >
                      </div>
                      <div class="af" data-dav-server={a.id}>
                        <div class="af-g">
                          <div class="af-l">Paired with</div>
                          <div class="af-c">
                            <span class="af-v" data-dav-paired-with={pm?.id ?? ""}
                              ><span>{pm ? `${pm.name} · ${pm.username}` : "None (separate account)"}</span><button
                                type="button"
                                data-dav-change-pairing
                                disabled={d.busy}
                                onclick={changePairing}>Change…</button
                              ></span
                            >
                          </div>
                        </div>
                        <div class="af-g">
                          <div class="af-h">Servers</div>
                          <div class="af-l"><label for="ad-dav-cal">Calendars</label></div>
                          <div class="af-c">
                            <input
                              id="ad-dav-cal"
                              type="url"
                              inputmode="url"
                              autocomplete="off"
                              spellcheck="false"
                              value={d.calendars}
                              disabled={d.busy}
                              oninput={(e) => (davEdit = { ...d, calendars: e.currentTarget.value, note: null, failed: false })}
                              data-dav-calendars
                            />
                          </div>
                          <div class="af-l"><label for="ad-dav-card">Contacts</label></div>
                          <div class="af-c">
                            <input
                              id="ad-dav-card"
                              type="url"
                              inputmode="url"
                              autocomplete="off"
                              spellcheck="false"
                              value={d.contacts}
                              disabled={d.busy}
                              aria-describedby="ad-dav-servers-help"
                              oninput={(e) => (davEdit = { ...d, contacts: e.currentTarget.value, note: null, failed: false })}
                              data-dav-contacts
                            />
                            <span class="af-help" class:error={d.failed} id="ad-dav-servers-help" role={d.note ? "status" : undefined} data-dav-servers-note
                              >{d.note ?? "Only https addresses. Leave as found unless your provider tells you otherwise."}</span
                            >
                          </div>
                        </div>
                        <div class="af-g">
                          <div class="af-h">Sign-in</div>
                          <div class="af-l">User name</div>
                          <div class="af-c"><span class="af-v">{a.username}</span></div>
                          <div class="af-l">{#if shared}Password{:else}<label for="ad-dav-password">Password</label>{/if}</div>
                          {#if shared && pm}
                          <div class="af-c">
                            <label class="af-v opt"
                              ><input type="checkbox" checked onchange={() => (davOwnPassword = a.id)} data-dav-same-password={a.id} />Same password as {pm.name}</label
                            >
                            <span class="af-help"
                              ><Icon name="lock" size={12} />Kept in the system keychain. Changing the password of {pm.name} offers to change it here too.</span
                            >
                          </div>
                          {:else}
                          <div class="af-c">
                            <span class="af-v"
                              ><input
                                id="ad-dav-password"
                                type="password"
                                autocomplete="new-password"
                                placeholder="Saved in the system keychain"
                                value={pw?.text ?? ""}
                                disabled={pw?.busy}
                                aria-invalid={pw?.failed ?? false}
                                aria-describedby="ad-dav-password-help"
                                oninput={(e) => (davPassword = { id: a.id, text: e.currentTarget.value, busy: false, note: null, failed: false })}
                                onkeydown={(e) => {
                                  if (e.key === "Enter") {
                                    e.preventDefault();
                                    void saveDavPassword(a);
                                  }
                                }}
                                data-dav-password-field
                              />{#if pw && pw.text !== ""}<button type="button" data-save-dav-password disabled={pw.busy} onclick={() => void saveDavPassword(a)}
                                  >{pw.busy ? "Checking…" : "Save password"}</button
                                >{/if}</span
                            >
                            <span class="af-help" class:error={pw?.failed ?? false} id="ad-dav-password-help" role={pw?.note ? "status" : undefined}
                              ><Icon name="lock" size={12} />{pw?.note ?? "Kept in the system keychain. A new password is kept only if the server accepts it."}</span
                            >
                          </div>
                          {/if}
                        </div>
                      </div>
                    {:else if tab === "subscription"}
                      <!-- The form pattern of the sheet (card ux-68, settings-acct-sheet-subscription). -->
                      {@const editingAddress = changingAddress === a.id}
                      <div class="af" data-subscription-form={a.id}>
                        <div class="af-g">
                          <div class="af-h">Calendar</div>
                          <div class="af-l">Source</div>
                          <div class="af-c"><span class="af-v">{a.host ?? "Calendar subscription"} · read-only calendar</span></div>
                          <div class="af-l">{#if editingAddress}<label for="ad-sub-address">Address</label>{:else}Address{/if}</div>
                          <div class="af-c">
                            {#if editingAddress}
                              <input
                                id="ad-sub-address"
                                type="url"
                                inputmode="url"
                                autocomplete="off"
                                spellcheck="false"
                                placeholder="https://… or webcal://…"
                                aria-label="Calendar address"
                                aria-invalid={addressError !== null}
                                aria-describedby="ad-sub-address-help"
                                bind:value={addressDraft}
                                disabled={addressBusy}
                                data-autofocus
                                onkeydown={(e) => {
                                  if (e.key === "Enter") {
                                    e.preventDefault();
                                    void saveAddress(a);
                                  } else if (e.key === "Escape" && !addressBusy) {
                                    e.preventDefault();
                                    e.stopPropagation();
                                    cancelAddress(a);
                                  }
                                }}
                              />
                              <span class="af-help" class:error={addressError !== null} id="ad-sub-address-help" role={addressError ? "alert" : undefined}
                                >{addressError ?? "NoMailer fetches it first and keeps it only if it is a calendar. The address is kept in the system keychain."}</span
                              >
                            {:else}
                              <span class="af-v"
                                ><span class="ad-q"><Icon name="lock" size={12} />Saved in the system keychain</span>
                                <button type="button" data-change-address={a.id} onclick={() => startAddress(a)}>Change address…</button></span
                              >
                            {/if}
                          </div>
                          <div class="af-l">Refresh</div>
                          <div class="af-c">
                            <span class="af-v"
                              ><button
                                type="button"
                                data-refresh-subscription={a.id}
                                title="Read the calendar again now"
                                disabled={refreshingSub !== null || editingAddress}
                                onclick={() => void refreshNow(a)}><Icon name="sync" size={14} />{refreshingSub === a.id ? "Refreshing…" : "Refresh now"}</button
                              ></span
                            >
                            {#if subscriptionNote}
                              <span class="af-help" role="status" data-subscription-note>{subscriptionNote}</span>
                            {/if}
                          </div>
                        </div>
                      </div>
                    {:else if tab === "remove"}
                      {@const outbox = removingOutbox?.id === a.id ? removingOutbox.count : 0}
                      <div class="ad-rm" data-remove-tab={a.id}>
                        <h3>Remove {a.name} from this computer</h3>
                        <h4><Icon name="trash" size={14} />Deleted from this computer</h4>
                        <ul>
                          {#if mail}
                            <li>Its mail stored on this computer</li>
                            {#if signsInWithOAuth(a)}
                              <li data-remove-oauth>The sign-in {providerOf(a.signInProfile)} gave NoMailer, kept in the system keychain</li>
                            {:else}
                              <li>{bridge?.settings.passwordsKept === "memory" ? "The password kept in this tab" : "The saved password in the system keychain"}</li>
                            {/if}
                            {#if outbox > 0}
                              <li data-remove-outbox>{outbox === 1 ? "One message" : `${outbox} messages`} in the Outbox, which will not be sent</li>
                            {/if}
                          {:else if a.dav}
                            <li>Its events and contacts stored on this computer</li>
                            <li>The saved password in the system keychain</li>
                          {:else}
                            <li>Its events stored on this computer</li>
                            <li>The saved calendar address in the system keychain</li>
                          {/if}
                        </ul>
                        <h4><Icon name="check" size={14} />Not touched</h4>
                        <ul>
                          {#if mail}
                            <li>Mail, calendars and contacts on the server</li>
                            <li>Your other accounts</li>
                            {#if signsInWithOAuth(a)}
                              {@const p = providerOf(a.signInProfile)}
                              <li data-remove-oauth-access>NoMailer's access in your {p} account. Remove it in the security settings of your {p} account.</li>
                            {/if}
                          {:else if a.dav}
                            <li>Calendars and contacts on the server</li>
                            <li>Your other accounts</li>
                          {:else}
                            <li>The published calendar; nothing is sent anywhere</li>
                          {/if}
                        </ul>
                        {#if nextDef}
                          <h4><Icon name="info" size={14} />Default account</h4>
                          <ul>
                            <li data-next-default={nextDef.id}>{a.name} is your default account. The next account in the list, {nextDef.name}, becomes the default.</li>
                          </ul>
                        {/if}
                        {#if mail && pairAccRemove(a)}
                          {@const p = pairAccRemove(a)!}
                          <label class="dv-also" data-remove-paired={p.id}>
                            <input type="checkbox" bind:checked={removePaired} />
                            <span
                              ><b>Also remove calendars and contacts from {p.host ?? p.name}</b><small
                                >Its events and contacts stored on this computer and its saved password are deleted. Nothing on the server changes.</small
                              ></span
                            >
                          </label>
                        {/if}
                        <p class="af-help later">{mail ? "You can add the account again later; its mail is downloaded again." : a.dav ? "You can add the calendars and contacts again later." : "You can subscribe to the calendar again later."}</p>
                      </div>
                    {/if}
                  </div>
                </div>
                <!-- Buttons that commit sit only here, on the right (card ux-68, the form pattern). -->
                <div class="as-foot">
                  {#if tab === "remove"}
                    <span class="as-hint">Nothing is removed until you press Remove {a.name}.</span>
                    <button type="button" data-details-done onclick={requestClose}>Done</button>
                    <button type="button" class="primary danger" data-remove-account={a.id} onclick={() => void remove(a)}
                      ><Icon name="trash" size={14} />Remove {a.name}</button
                    >
                  {:else if tab === "general" && a.dav && pairEdited(a)}
                    {@const pd = pairOf(a)}
                    {@const now = pairedMail(a, accounts)}
                    <span class="as-hint">{now ? `Paired with ${now.name} until you save.` : "Not paired yet. Save applies it."}</span>
                    <button type="button" class="quiet" data-dav-pair-discard onclick={() => (pairDraft = null)} disabled={pd.busy}>Discard changes</button>
                    <button type="button" class="primary" data-dav-pair-save onclick={() => void savePairing(a)} disabled={pd.busy}
                      >{pd.busy ? (pd.mail !== null && pd.same ? "Checking…" : "Saving…") : "Save"}</button
                    >
                  {:else if tab === "dav" && davEdited(a)}
                    {@const d = davDraft(a)}
                    <span class="as-hint">The servers in use stay until the new ones are saved.</span>
                    <button type="button" class="quiet" data-dav-discard onclick={() => (davEdit = null)} disabled={d.busy}>Discard changes</button>
                    <button type="button" data-dav-test onclick={() => void testDavServers(a, false)} disabled={d.busy}>{d.busy ? "Testing…" : "Test"}</button>
                    <button type="button" class="primary" data-dav-save onclick={() => void testDavServers(a, true)} disabled={d.busy}>Save</button>
                  {:else if tab === "subscription" && changingAddress === a.id}
                    <span class="as-hint">The current address stays until the new one is saved.</span>
                    <button type="button" class="quiet" data-cancel-address onclick={() => cancelAddress(a)} disabled={addressBusy}>Cancel</button>
                    <button type="button" class="primary" data-save-address onclick={() => void saveAddress(a)} disabled={addressBusy || addressDraft.trim() === ""}
                      >{addressBusy ? "Checking…" : "Save address"}</button
                    >
                  {:else}
                    <span class="as-hint">Changes on this tab are saved as you make them.</span>
                    <button type="button" class="primary" data-details-done onclick={requestClose}>Done</button>
                  {/if}
                </div>
              {/if}
            </div>
          </Sheet>
        {/if}
        {#if accounts.length > 1}
          <p class="sr-only" id="grip-hint">Press Alt+Up or Alt+Down to move the account.</p>
          <p class="sr-only" role="status" data-order-note>{orderNote}</p>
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
          {#if bridge?.showsOfficeFiles}
            <div class="row">
              <div class="text">
                <span class="label" id="office-files-label">Open Office files in</span>
                <span class="desc">What a click on an attached Word, Excel or PowerPoint file does. The file’s menu always offers the other way.</span>
              </div>
              <button
                type="button"
                class="choice"
                bind:this={officeButton}
                aria-haspopup="listbox"
                aria-expanded={officeOpen}
                aria-label="Open Office files in: {officeChoice}"
                onclick={() => (officeOpen = !officeOpen)}
              >
                <span class="choice-text">{officeChoice}</span><Icon name="chevronDown" size={12} />
              </button>
            </div>
          {/if}
        </section>
        {#if officeOpen && officeButton}
          <PopList
            anchor={officeButton}
            groups={[{ items: OFFICE_CHOICES }]}
            selected={prefs.officeFiles}
            label="Open Office files in"
            onselect={(v) => {
              setPref("officeFiles", v === "system" ? "system" : "nomailer");
              officeOpen = false;
            }}
            onclose={() => (officeOpen = false)}
          />
        {/if}
        {#if tray && bridge?.setTrayStatus !== undefined}
          {@const t = tray}
          <section class="section" aria-label={trayWords.block}>
            <h2>{trayWords.block}</h2>
            <div class="row">
              <div class="text">
                <span class="label">Show NoMailer in {trayWords.where}</span>
                <span class="desc">Unread mail, today's meetings and quick commands, one click away. When you close the window, NoMailer keeps running to sync and notify you. {trayWords.quit}</span>
              </div>
              <Switch label={`Show NoMailer in ${trayWords.where}`} checked={t.shown} onchange={(on) => void setTray(on, t.details)} />
            </div>
            <div class="row sub" class:off={!t.shown}>
              <div class="text">
                <span class="label">Show senders, subjects and meeting titles</span>
                <span class="desc">Off shows only how many messages are unread in each account, and meeting times. Turn off if others can see your screen.</span>
              </div>
              <Switch
                label="Show senders, subjects and meeting titles"
                checked={t.details}
                disabled={!t.shown}
                onchange={(on) => void setTray(t.shown, on)}
              />
            </div>
          </section>
        {/if}
      {:else if page === "appearance"}
        <h1>Appearance</h1>
        <p class="lead">How NoMailer looks. Changes apply right away.</p>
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
          <div class="row" class:dim={prefs.readingPane === "off"}>
            <div class="text">
              <span class="label">When a folder opens</span>
              <span class="desc">{prefs.readingPane === "off" ? "Only with a reading pane." : "Which message the reading pane shows. It is marked as read as set below."}</span>
            </div>
            <select
              aria-label="When a folder opens"
              value={prefs.whenFolderOpens}
              disabled={prefs.readingPane === "off"}
              title={WHEN_OPENS_CHOICES.find((c) => c.value === prefs.whenFolderOpens)?.hint}
              onchange={(e) => setPref("whenFolderOpens", parseWhenOpens(e.currentTarget.value))}
            >
              {#each WHEN_OPENS_CHOICES as c (c.value)}
                <option value={c.value} title={c.hint}>{c.label}</option>
              {/each}
            </select>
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
          <div class="row">
            <div class="text">
              <span class="label">Turn addresses into links</span>
              <span class="desc">Web and email addresses written as plain text in a message open with a click.</span>
            </div>
            <Switch label="Turn addresses into links" checked={prefs.textLinks} onchange={(on) => setPref("textLinks", on)} />
          </div>
        </section>
      {:else if page === "shortcuts"}
        <h1>Keyboard shortcuts</h1>
        <p class="lead">The Outlook shortcuts you know. On a Mac they follow Outlook for Mac.</p>
        <div class="sc-top">
          <input
            class="sc-filter"
            type="search"
            placeholder="Filter shortcuts"
            aria-label="Filter shortcuts"
            bind:value={shortcutQuery}
          />
          <span class="sc-note">Shortcuts can't be changed.</span>
        </div>
        {@const shown = filterRows(SHORTCUT_ROWS, shortcutQuery)}
        {#if shown.length === 0}
          <p class="lead">No shortcut matches "{shortcutQuery}".</p>
        {/if}
        <div class="sc-cols">
          {#each [GROUPS.slice(0, 2), GROUPS.slice(2)] as column, c (c)}
          <div class="sc-col">
          {#each column as group (group)}
            {@const rows = shown.filter((r) => r.group === group)}
            {#if rows.length > 0}
              <section class="section sc-section" aria-label={group}>
                <table>
                  <thead>
                    <tr><th scope="col">{group}</th><th scope="col" class="k">macOS</th><th scope="col" class="k w">Windows</th></tr>
                  </thead>
                  <tbody>
                    {#each rows as r (r.action)}
                      <tr title={r.note}>
                        <td>{r.label}</td>
                        <td class="k" title={r.alsoMac.length > 0 ? `Also ${r.alsoMac.join(", ")}` : undefined}>
                          {#if r.mac.length > 0}{#each r.mac as c, n (n)}<kbd>{c}</kbd>{/each}{:else}<span class="na">Not set</span>{/if}
                        </td>
                        <td class="k w" title={r.alsoWindows.length > 0 ? `Also ${r.alsoWindows.join(", ")}` : undefined}>
                          {#if r.windows.length > 0}{#each r.windows as c, n (n)}<kbd>{c}</kbd>{/each}{:else}<span class="na">Not set</span>{/if}
                        </td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </section>
            {/if}
          {/each}
          </div>
          {/each}
        </div>
      {:else if page === "calendar"}
        <h1>Calendar</h1>
        <p class="lead">What the calendar shows. Changes apply right away, on this computer.</p>
        <section class="section" id="new-events">
          <h2>New events</h2>
          <div class="row">
            <div class="text">
              <span class="label" id="new-events-label">New events go to</span>
              <span class="desc">The calendar a new event starts in. You can change it in each event.</span>
            </div>
            {#if calendarChoicesLoaded && writableChoices.length === 0}
              <span class="desc">No calendar you can add events to.</span>
            {:else}
              <button
                type="button"
                class="choice"
                bind:this={newEventButton}
                aria-haspopup="listbox"
                aria-expanded={newEventOpen}
                aria-labelledby="new-events-label"
                aria-label="New events go to: {newEventLabel}"
                onclick={() => (newEventOpen = !newEventOpen)}
              >
                <span class="choice-text">{newEventLabel}</span><Icon name="chevronDown" size={12} />
              </button>
            {/if}
          </div>
          {#if newEventNotice}
            <p class="desc notice" role="status">{newEventNotice}</p>
          {/if}
        </section>
        {#if newEventOpen && newEventButton}
          <PopList
            anchor={newEventButton}
            groups={newEventGroups}
            selected={newEventPrefs.target.kind === "last" ? "last" : chosenCalendar ? String(chosenCalendar.id) : null}
            label="New events go to"
            onselect={chooseNewEvent}
            onclose={() => (newEventOpen = false)}
          />
        {/if}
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
      {:else if page === "compose"}
        <h1>Compose</h1>
        <p class="lead">How new messages, replies and forwards start. Changes apply right away, to every account on this computer.</p>
        <section class="section">
          <h2>Message font</h2>
          {#each [{ which: "new", label: "New messages", desc: "The font your text starts in.", font: prefs.composeFont }, { which: "reply", label: "Replies and forwards", desc: "Same as new messages, or a font of their own.", font: prefs.replyOwn ? prefs.replyFont : prefs.composeFont }] as const as r (r.which)}
            <div class="row">
              <div class="text">
                <span class="label">{r.label}</span>
                <span class="desc">{r.desc}</span>
              </div>
              <span class="font-row">
                <select aria-label="{r.label} font" value={r.font.family ?? ""} onchange={(e) => setComposeFont(r.which, { family: e.currentTarget.value === "" ? null : e.currentTarget.value })}>
                  {#each FONT_FAMILIES as f (f.label)}
                    <option value={f.value ?? ""}>{f.value === null ? "System font (default)" : f.label}</option>
                  {/each}
                </select>
                <select aria-label="{r.label} size" value={String(r.font.size)} onchange={(e) => setComposeFont(r.which, { size: Number(e.currentTarget.value) })}>
                  {#each COMPOSE_SIZES as n (n)}
                    <option value={String(n)}>{n}</option>
                  {/each}
                </select>
                <select aria-label="{r.label} colour" value={r.font.colour ?? ""} onchange={(e) => setComposeFont(r.which, { colour: e.currentTarget.value === "" ? null : e.currentTarget.value })}>
                  <option value="">Automatic</option>
                  {#each TEXT_COLOURS as c (c.value)}
                    <option value={c.value}>{c.name}</option>
                  {/each}
                </select>
              </span>
            </div>
          {/each}
          {#if prefs.replyOwn}
            <div class="row">
              <div class="text"><span class="desc">Replies and forwards use a font of their own.</span></div>
              <button type="button" onclick={() => setPref("replyOwn", false)}>Same as new messages</button>
            </div>
          {/if}
          <div class="paper-pair" aria-label="Preview">
            <div class="paper" style={sampleStyle(prefs.composeFont)}>
              <strong class="paper-h">New message</strong>
              <p>Hi Lan,</p>
              <p>Here is the plan for Saturday.</p>
            </div>
            <div class="paper" style={sampleStyle(prefs.replyOwn ? prefs.replyFont : prefs.composeFont)}>
              <strong class="paper-h">Reply</strong>
              <p>Thanks, that works for us.</p>
            </div>
          </div>
          <p class="desc">The system font is the font of your computer's own apps. With it, a message you send names no font, so each reader shows it in its own. Any other choice is sent with the message.</p>
        </section>
        <section class="section">
          <h2>Replies and forwards</h2>
          <div class="row">
            <div class="text">
              <span class="label">Mark my comments with</span>
              <span class="desc">When you type inside the original message, your text starts with this name in brackets. Empty uses the name of the address you send from.</span>
            </div>
            <span class="font-row">
              <input type="text" aria-label="Name for my comments" maxlength="80" placeholder="Your name" value={prefs.commentName} onchange={(e) => setPref("commentName", e.currentTarget.value.trim())} />
              <Switch label="Mark my comments" checked={prefs.commentMark} onchange={(on) => setPref("commentMark", on)} />
            </span>
          </div>
          <div class="row">
            <div class="text">
              <span class="label">Colour of my comments</span>
              <span class="desc">Your text inside the original message is in this colour. Automatic leaves it as it is.</span>
            </div>
            <select aria-label="Colour of my comments" value={prefs.commentColour ?? ""} onchange={(e) => setPref("commentColour", e.currentTarget.value === "" ? null : e.currentTarget.value)}>
              <option value="">Automatic</option>
              {#each TEXT_COLOURS as c (c.value)}
                <option value={c.value}>{c.name}</option>
              {/each}
            </select>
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
          They are stored as messages in a folder named Templates on the server, which NoMailer does not show with your mail. An account that keeps no mail on a server (POP3) keeps them on this computer only.
        </p>
      {:else if page === "auto-replies"}
        <div class="head">
          <div>
            <h1>Automatic replies</h1>
            <p class="lead">Replies the server sends while you are away, even when NoMailer is closed.</p>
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
            {#if rulesState?.arrival}
              <p class="lead" data-arrival-rules>{ARRIVAL_LINE}<HelpTip label="About rules for this account" text={ARRIVAL_HELP} /></p>
            {:else if rulesState?.local}
              <p class="lead" data-local-rules>{LOCAL_LINE}<HelpTip label="About rules for this account" text={LOCAL_HELP} /></p>
            {:else if rulesState?.checking}
              <p class="lead" data-rules-checking>{CHECKING_LINE}</p>
            {:else}
              <p class="lead">Rules run on the server.<HelpTip label="About rules" text="They apply on every device, even when NoMailer is closed, and stay in step with webmail." /></p>
            {/if}
          </div>
          <div class="head-actions">
            {#if rulesState?.arrival && rulesState.rows.length > 0}
              <button onclick={() => (runningRules = true)} data-run-rules-now-open>Run now…</button>
            {/if}
            <button class="primary" disabled={!rulesState?.supported} onclick={() => (editingRules = true)}>
              {rulesState && rulesState.rows.length > 0 ? "Edit rules…" : "New rule…"}
            </button>
          </div>
        </div>
        {@render accountPicker()}
        {#if rulesState === null}
          <p class="desc">{account ? "Loading…" : "Add an account first."}</p>
        {:else if !rulesState.supported && rulesState.checking}
          <section class="section"><p class="row desc">{CHECKING_LINE}</p></section>
        {:else if !rulesState.supported}
          <section class="section"><p class="row desc">This server doesn't support rules.</p></section>
        {:else}
          {#if rulesState.error}
            <p class="notice note">Not saved: {rulesState.error}</p>
          {:else if rulesState.pending}
            <p class="notice note">Saving to the server…</p>
          {/if}
          {#if rulesState.conflict}
            <p class="notice note">Rules changed in webmail. Your last changes were not saved; open Edit rules to apply them again or keep the webmail version.</p>
          {/if}
          {#if rulesState.reserved}
            <p class="notice note">The server's script for automatic replies ("{rulesState.reserved.name}") is active, so these rules do not run until Automatic replies are switched off.</p>
          {/if}
          {#if rulesState.unreadable}
            <p class="notice note">NoMailer cannot read the rules script ("{rulesState.unreadable.name}") on the server. Change the rules in webmail.</p>
          {/if}
          {#if rulesState.local && rulesState.webmailFilters.length > 0}
            <div class="missing-mail" role="note" data-webmail-filters>
              <b><Icon name="info" size={14} />{MISSING_TITLE}<HelpTip label="Why mail is missing" text={MISSING_HELP} /></b>
              <ul>
                {#each rulesState.webmailFilters as filter, i (i)}
                  <li>{filter.name} · {filter.summary}</li>
                {/each}
              </ul>
              <div class="foot">{MISSING_FOOT}</div>
            </div>
          {/if}
          <section class="section">
            {#each rulesState.rows as row (row.block)}
              <div class="row">
                <div class="text">
                  <span class="label"
                    >{row.name}{row.enabled ? "" : " (off)"}{row.rule ? "" : " · Created in webmail"}{#if folderNotFound(row.rule, rulesState)}<span
                        class="rule-tag"
                        data-folder-missing>Folder not found</span
                      >{/if}</span
                  >
                  <span class="desc">{row.rule ? ruleSummary(row.rule, rulesState.local, rulesState.folders, rulesState.arrival) : row.summary}</span>
                </div>
              </div>
            {:else}
              <p class="row desc">No rules yet.</p>
            {/each}
          </section>
          {#if rulesState.arrival}
            <p class="desc hint" data-arrival-caption>
              <Icon name="info" size={14} />{ARRIVAL_CAPTION}<HelpTip label="Why other devices see it first" text={ARRIVAL_CAPTION_HELP} />
            </p>
          {:else}
            <p class="desc hint"><Icon name="info" size={14} />Rules run from top to bottom.</p>
          {/if}
          {#if rulesState.kept && rulesState.kept.length > 0}
            {@const kept = rulesState.kept}
            <div class="kept-strip" role="note" data-kept-rules>
              <Icon name="info" size={14} />
              <div><b>{keptTitle(kept.length)}</b><span>{KEPT_TEXT}</span></div>
            </div>
            <section class="section kept" aria-labelledby="kept-title">
              <h2 id="kept-title">Kept on this computer · not running</h2>
              {#each kept as row (row.block)}
                <div class="row">
                  <div class="text">
                    <span class="label">{row.name}</span>
                    <span class="desc">{row.rule ? ruleSummary(row.rule, false) : row.summary}</span>
                  </div>
                </div>
              {/each}
            </section>
            <div class="kept-foot">
              <button onclick={() => (deletingKept = true)} data-delete-kept>Delete these rules</button>
              {#if keptError}<p class="notice note" role="alert">{keptError}</p>{/if}
            </div>
          {/if}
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
        <p class="lead">What NoMailer tells you about while you work in other apps.</p>
        <p class="notice note">The system decides whether notifications appear. If you do not see them, allow NoMailer in the system's notification settings.</p>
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
        <p class="lead">NoMailer never tells senders when you open their messages.</p>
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
      {:else if page === "outlook"}
        <h1>Moving from Outlook</h1>
        <p class="lead">
          For people moving a mailbox from Outlook, and the IT admins who help them. Mail on the server comes over by itself; these are the things Outlook kept on the computer.
        </p>
        {#if mailAccounts.length === 0}
          <section class="section" data-outlook-empty>
            <div class="row">
              <div class="text">
                <span class="label">Add a mail account first.</span>
                <span class="desc">The steps below work on one account.</span>
              </div>
              <button class="primary" onclick={() => (adding = true)}><Icon name="plus" />Add account…</button>
            </div>
          </section>
        {/if}
        <section class="section">
          <div class="row">
            <div class="text">
              <span class="label">Account</span>
              <span class="desc">The account you are moving to. Each step below works on it.</span>
            </div>
            <select aria-label="Account" disabled={mailAccounts.length === 0} value={accountId ?? ""} onchange={(e) => chooseAccount(Number(e.currentTarget.value))}>
              {#each mailAccounts as a (a.id)}
                <option value={a.id}>{a.name} ({a.username})</option>
              {/each}
            </select>
          </div>
        </section>
        <section class="section" data-outlook-bring>
          <h2>Bring over from Outlook</h2>
          {#if !hiddenPages.has("import")}
            <div class="row">
              <span class="row-icon" aria-hidden="true"><Icon name="import" /></span>
              <div class="text">
                <span class="label">Import mail from an Outlook data file (.pst)</span>
                <span class="desc">
                  Mail Outlook kept only on this computer. {account?.downloadsMail
                    ? "It is kept in folders on this computer."
                    : `It is uploaded to ${account?.name ?? "the account"} in the background.`}
                </span>
              </div>
              <button disabled={account === null} onclick={() => void show("import")}>Import…</button>
            </div>
          {/if}
          <div class="row">
            <span class="row-icon" aria-hidden="true"><Icon name="signature" /></span>
            <div class="text">
              <span class="label">Set up your signature</span>
              <span class="desc">Outlook signatures stay in Outlook. Paste yours, pictures included.</span>
            </div>
            <button disabled={account === null} onclick={() => void show("signatures")}>Signatures…</button>
          </div>
          {#if rulesState === null || rulesState.supported}
            <div class="row">
              <span class="row-icon" aria-hidden="true"><Icon name="rules" /></span>
              <div class="text">
                <span class="label">Recreate your rules</span>
                <span class="desc">
                  Rules you made in Outlook on your computer don't move. {account?.downloadsMail
                    ? "Rules run on this computer while mail downloads."
                    : "Rules on the server are already here."}
                </span>
              </div>
              <button disabled={account === null} onclick={() => void show("rules")}>Rules…</button>
            </div>
          {/if}
        </section>
        <section class="section" data-outlook-look>
          <h2>Look like Outlook</h2>
          <div class="row">
            <span class="row-icon" aria-hidden="true"><Icon name="palette" /></span>
            <div class="text">
              <span class="label">Density</span>
              <span class="desc">Comfortable adds a preview line, like Outlook's default. Same setting as Appearance.</span>
            </div>
            <Segmented
              label="Density"
              value={prefs.density}
              options={[{ value: "compact", label: "Compact" }, { value: "comfortable", label: "Comfortable" }]}
              onchange={(v) => setPref("density", v)}
            />
          </div>
          <div class="row">
            <span class="row-icon" aria-hidden="true"><Icon name="mail" /></span>
            <div class="text">
              <span class="label">Reading pane</span>
              <span class="desc">Where a message opens. Same setting as Appearance.</span>
            </div>
            <Segmented
              label="Reading pane"
              value={prefs.readingPane}
              options={[{ value: "right", label: "Right" }, { value: "bottom", label: "Bottom" }, { value: "off", label: "Off" }]}
              onchange={(v) => setPref("readingPane", v)}
            />
          </div>
        </section>
      {:else if page === "diagnostics"}
        <h1>Diagnostics</h1>
        <p class="lead">Information that helps the maintainers find a problem.</p>
        <section class="section" aria-label="Support">
          <h2>Support</h2>
          <div class="row">
            <div class="text">
              <label class="label" for="support-contact">Support contact</label>
              <span class="desc">The address Report a problem sends to. Usually set by whoever installed NoMailer for you.</span>
            </div>
            <div class="support-col">
              <input
                id="support-contact"
                type="email"
                autocomplete="off"
                spellcheck="false"
                placeholder="support@example.test"
                bind:this={supportInput}
                bind:value={supportDraft}
                aria-invalid={supportError !== null}
                aria-describedby="support-contact-note"
                onblur={() => void saveSupport()}
                onkeydown={(e) => {
                  if (e.key === "Enter") void saveSupport();
                }}
                data-support-contact
              />
              {#if supportError}
                <small id="support-contact-note" class="error" role="alert">{supportError}</small>
              {:else}
                <small id="support-contact-note">Leave empty to only save reports to a file.</small>
              {/if}
            </div>
          </div>
        </section>
        <section class="section" aria-label="Problem report">
          <h2>Problem report</h2>
          {#if (embedded && onreportproblem) || bridge?.openReportProblem}
            <div class="row">
              <div class="text">
                <span class="label">Report a problem</span>
                <span class="desc">Describe what went wrong and send it with the problem report to your support contact.</span>
              </div>
              <button onclick={reportProblem} data-settings-report-problem>Report a problem…</button>
            </div>
          {/if}
          <div class="row">
            <div class="text">
              <span class="label">Problem report</span>
              <span class="desc">A text file with versions, settings and recent log lines. You see it before it is saved; it holds no mail, addresses or passwords.</span>
            </div>
            <button onclick={() => (reporting = true)}>Save problem report…</button>
          </div>
        </section>
      {:else if page === "about"}
        <h1>About NoMailer</h1>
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
                  {progressText(updateProgress)} NoMailer restarts when it is done.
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
              <span class="desc">The licences of the third-party software NoMailer includes.</span>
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
    onreload={reloadRules}
    oncancel={() => { editingRules = false; void loadMail(); }}
    ondismiss={() => act(async () => { await bridge!.dismissRulesFailure(accountId!); })}
    onnewfolder={account?.downloadsMail ? newRuleFolder : undefined}
  />
{/if}
{#if runningRules && rulesState?.arrival}
  <RunRulesNow
    rules={rulesState}
    exec={execLocalRules}
    ondone={() => { runningRules = false; void loadMail(); }}
    oncancel={() => (runningRules = false)}
  />
{/if}
{#if unpairAsk}
  {@const ua = accounts.find((x) => x.id === unpairAsk?.id) ?? null}
  {@const from = ua ? pairedMail(ua, accounts) : null}
  {#if ua && from}
    {@const notes = unpairNotes(ua, accounts)}
    <UnpairDialog
      host={ua.host ?? ua.name}
      from={from.name}
      password={notes.password}
      sender={notes.sender?.name ?? null}
      busy={pairOf(ua).busy}
      error={pairOf(ua).error}
      onconfirm={() => void savePairing(ua, true)}
      oncancel={() => {
        unpairAsk = null;
        pairDraft = null;
      }}
    />
  {/if}
{/if}
{#if deletingKept && rulesState?.kept}
  <AskDialog
    title="Delete these rules"
    text={keptConfirm(rulesState.kept.length)}
    action="Delete"
    danger
    onconfirm={() => void deleteKept()}
    oncancel={() => (deletingKept = false)}
  />
{/if}
{#if ruleFolder && account}
  {@const open = ruleFolder}
  <NewFolderDialog
    accountName={account.name}
    mailboxes={open.mailboxes}
    oncreate={createRuleFolder}
    oncancel={cancelRuleFolder}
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
  .sc-top {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    margin-bottom: var(--space-4);
  }
  .sc-filter {
    flex: 1;
    max-width: 340px;
  }
  .sc-note {
    margin-left: auto;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .sc-cols {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-4);
    align-items: start;
  }
  .sc-col {
    display: grid;
    gap: var(--space-4);
  }
  .sc-section {
    margin-bottom: 0;
  }
  .sc-section table {
    width: 100%;
    border-collapse: collapse;
  }
  .sc-section th {
    padding: var(--space-3) var(--space-3);
    text-align: left;
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-tertiary);
    border-bottom: 1px solid var(--line);
  }
  .sc-section th.k,
  .sc-section td.k {
    text-align: right;
    white-space: nowrap;
  }
  .sc-section td {
    padding: 4px var(--space-3);
    border-top: 1px solid var(--line);
    font-size: var(--text-md);
    height: 31px;
  }
  .sc-section tbody tr:first-child td {
    border-top: 0;
  }
  .sc-section kbd {
    display: inline-block;
    min-width: 20px;
    margin-left: 2px;
    padding: 0 5px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    background: var(--surface-sunken);
    font: inherit;
    font-size: var(--text-sm);
    text-align: center;
  }
  .sc-section .na {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  @media (max-width: 900px) {
    .sc-cols {
      grid-template-columns: 1fr;
    }
  }
  .lead {
    margin: 0 0 var(--space-5);
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  /* Webmail filters that keep mail from a POP account (card p6-02; screen settings-rules-pop). */
  .head-actions {
    display: flex;
    gap: 8px;
  }
  /* Rules kept on this computer after the server began to keep rules (card p5-14). */
  .kept-strip {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin: 0 0 12px;
    padding: 10px 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    font-size: var(--text-md);
  }
  .kept-strip > div {
    display: grid;
    gap: 2px;
  }
  .kept-strip span {
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .kept .label,
  .kept .desc {
    color: var(--text-tertiary);
    font-weight: 500;
  }
  .kept-foot {
    margin: calc(-1 * var(--space-3)) 0 var(--space-5);
  }
  .missing-mail {
    margin: 0 0 12px;
    padding: 10px 14px;
    border: 1px solid var(--sun-line);
    border-radius: var(--radius-md);
    background: var(--sun-soft);
    color: var(--text);
    font-size: var(--text-md);
  }
  .missing-mail > b {
    display: flex;
    gap: 6px;
    align-items: center;
    margin-bottom: 4px;
  }
  .missing-mail ul {
    display: grid;
    gap: 2px;
    margin: 0;
    padding-left: 18px;
    font-size: var(--text-sm);
  }
  .missing-mail .foot {
    margin-top: 6px;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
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
  .font-row {
    display: inline-flex;
    gap: var(--space-2);
  }
  .paper-pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
    margin: var(--space-3) 0;
  }
  .paper {
    background: #fff;
    border: 1px solid var(--line);
    border-radius: var(--radius-md, 6px);
    padding: var(--space-3) var(--space-4);
  }
  .paper p {
    margin: 0.4em 0 0;
  }
  .paper-h {
    font: 600 11px var(--font-ui);
    color: #6b6b6b;
    text-transform: uppercase;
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
  .support-col {
    display: grid;
    flex: none;
    gap: var(--space-1);
    justify-items: end;
  }
  .support-col input {
    width: 280px;
  }
  .support-col small {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .support-col small.error {
    color: var(--danger);
  }
  .support-col input[aria-invalid="true"] {
    border-color: var(--danger);
  }
  .row + .row {
    border-top: 1px solid var(--line);
  }
  /* A switch that depends on the one above it (the tray's details). */
  .row.sub {
    padding-left: calc(var(--space-5) + var(--space-6));
  }
  .row.sub.off .text {
    color: var(--text-tertiary);
  }
  .row-icon {
    display: grid;
    flex: none;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm);
    background: var(--surface-selected);
    color: var(--accent);
  }
  .row.dim .label,
  .row.dim .desc {
    opacity: 0.55;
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
  .rule-tag {
    display: inline-block;
    margin-left: 6px;
    font-size: 10.5px;
    font-weight: 650;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--sun-soft);
    box-shadow: inset 0 0 0 1px var(--sun-line);
  }
  .trademarks {
    margin-top: 16px;
    max-width: 640px;
  }
  .desc {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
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
  .status-dot.err {
    background: var(--danger);
  }
  /* A short word beside the dot when the account needs the user (card ux-65): the row keeps its height. */
  .status-line {
    flex: none;
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  .status-line.err {
    color: var(--danger);
    font-weight: var(--weight-strong);
  }
  .status-line.warn {
    color: var(--sun-text);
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
    gap: 2px;
    margin-top: var(--space-2);
    padding: 0 14px;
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
  .ad-tab:hover:not(:disabled):not([aria-selected="true"]) {
    background: var(--surface-hover);
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
  }
  .ad-tab:disabled {
    color: var(--text-disabled, var(--text-tertiary));
    opacity: 0.6;
  }
  /* Remove stands apart at the right and turns red when chosen (card ux-65). */
  .ad-tab.rm {
    margin-left: auto;
  }
  .ad-tab.rm[aria-selected="true"] {
    border-bottom-color: var(--danger);
    color: var(--danger);
  }
  .ad-panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .ad-rm h3 {
    margin: 0 0 var(--space-2);
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  .ad-rm h4 {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: var(--space-2) 0 2px;
    font-size: var(--text-md);
    font-weight: var(--weight-strong);
  }
  .ad-rm .later {
    margin-top: var(--space-4);
  }
  .ad-rm ul {
    margin: 0;
    padding-left: calc(var(--space-5) + 6px);
    display: grid;
    gap: 2px;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .ad-q {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--text-secondary);
    font-size: var(--text-sm);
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
  .ad-sync.err {
    color: var(--danger);
    font-weight: var(--weight-strong);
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
  .limit-notice {
    display: block;
  }
  /* Advanced of Offline mail (card perf-07, settings-offline-speed): the
     Disclosure of the design system, a row across both columns. */
  .sp-disc {
    grid-column: 1 / -1;
    justify-self: start;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 28px;
    margin-left: -2px;
    padding: 0 6px 0 2px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
    font-size: var(--text-md);
    font-weight: var(--weight-medium);
  }
  .sp-disc[aria-expanded="true"] :global(.icon) {
    transform: rotate(90deg);
  }
  .sp-sum {
    margin-left: 6px;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    font-weight: 400;
  }
  .sp-list {
    display: grid;
    gap: 8px;
    padding-top: 5px;
  }
  .sp-r {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr);
    gap: 10px;
    align-items: start;
  }
  .sp-r input {
    margin-top: 2px;
  }
  .sp-t {
    display: grid;
    gap: 1px;
  }
  .sp-t > span {
    color: var(--text);
    font-size: var(--text-md);
    line-height: 1.35;
  }
  .sp-t small {
    max-width: 440px;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .af-v.ad-cols {
    justify-content: flex-start;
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
  /* Card p5-15: a CalDAV and CardDAV account (settings-acct-sheet-dav, settings-acct-sheet-list-dav). */
  .pe-sel {
    width: auto;
    min-width: 300px;
    max-width: 460px;
  }
  .pe-box {
    margin-top: 10px;
    padding: 10px 12px;
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    font-size: var(--text-sm);
    color: var(--text-secondary);
    line-height: 1.45;
    max-width: 460px;
    box-sizing: border-box;
  }
  .pe-box b {
    color: var(--text);
    font-weight: 650;
  }
  .pe-box ul {
    margin: 4px 0 0;
    padding-left: 16px;
    display: grid;
    gap: 3px;
  }
  .pe-chk {
    margin-top: 10px;
    align-items: flex-start;
  }
  .pe-chk span {
    display: grid;
    gap: 1px;
  }
  .pe-chk small {
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .pe-off {
    display: flex;
    gap: 10px;
    align-items: center;
    width: 100%;
    max-width: 460px;
    padding: 10px 12px;
    border: 1px solid var(--accent);
    border-radius: var(--radius-md);
    background: color-mix(in srgb, var(--accent-soft) 40%, var(--surface));
    box-sizing: border-box;
  }
  .pe-off + .pe-off {
    margin-top: 8px;
  }
  .pe-off > :global(svg) {
    color: var(--accent-soft-text);
    flex: none;
  }
  .pe-off > div {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .pe-off b {
    font-weight: 650;
    color: var(--text);
    font-size: var(--text-md);
    overflow-wrap: anywhere;
  }
  .pe-off small {
    color: var(--text-secondary);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .dv-pair {
    display: flex;
    gap: 10px;
    align-items: center;
    width: 100%;
    max-width: 440px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
    box-sizing: border-box;
  }
  .dv-pair > :global(svg) {
    color: var(--text-tertiary);
    flex: none;
  }
  .dv-pair > div {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .dv-pair b {
    font-weight: var(--weight-strong);
    color: var(--text);
    font-size: var(--text-md);
    overflow-wrap: anywhere;
  }
  .dv-pair small {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .dv-none {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin: var(--space-2) 0 0;
    font-size: var(--text-sm);
    color: var(--text-secondary);
    line-height: 1.45;
    max-width: 440px;
  }
  .dv-none > :global(svg),
  .dv-none > .spin-icon {
    flex: none;
    margin-top: 2px;
    color: var(--text-tertiary);
  }
  .dv-none.err {
    color: var(--danger);
  }
  .spin-icon {
    display: inline-grid;
    animation: dv-spin 1s linear infinite;
  }
  @keyframes dv-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin-icon {
      animation: none;
    }
  }
  .dv-also {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    margin-top: 14px;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .dv-also input {
    margin-top: 2px;
  }
  .dv-also b {
    display: block;
    font-weight: var(--weight-strong);
    color: var(--text);
    font-size: var(--text-md);
  }
  .dv-also small {
    color: var(--text-secondary);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .af-v.opt {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  .row.account.nested {
    margin-left: 34px;
  }
  .row.account.nested .initial {
    width: 26px;
    height: 26px;
  }
  .initial.dav {
    display: grid;
    place-items: center;
  }
  .dav-sum {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    margin: var(--space-4) var(--space-5) 0;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-sunken);
    color: var(--text-secondary);
  }
  .dav-sum > div {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .dav-sum b {
    color: var(--text);
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  .dav-sum small {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .dav-url {
    overflow-wrap: anywhere;
    font-family: var(--font-mono, ui-monospace, monospace);
    font-size: var(--text-sm);
  }
  .choice {
    display: inline-flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    min-width: 15.5rem;
    max-width: 22rem;
  }
  .choice-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .notice {
    margin: 0;
    padding: 0 var(--space-6) var(--space-4);
    color: var(--warning, var(--text-secondary));
  }
</style>
