<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import type { ImageChoice } from "./lib/remoteImages";
  import { createScheduler, type Scheduler } from "./lib/updateSchedule";
  import {
    getBridge,
    type Account,
    type CoreBridge,
    type OpenTarget,
    type TrayCommand,
    type Draft,
    type EmailRow,
    type LocalMailStatus,
    type FailedChange,
    type Mailbox,
    type Message,
    type SearchFilters,
    type SearchTarget,
    type AutoReplies as AutoRepliesState,
    type Rules as RulesState,
    type OutboxItem,
    type Quota,
    type SettingsPage,
    type SettingsTopic,
    type SignatureState,
    type SyncErrorEvent,
    type ReplyMode,
    type PimSearchResults,
    type EventHit,
    type ContactHit,
    type ListSort,
    type ReadFilter,
    type CategoryDef,
    type FollowUpTarget,
    type EmlFile,
    type FileDropEvent,
    type MailCoverage,
    type OfflineMail,
    type UpdateOffer,
    type UpdateProgress,
    type RulesSorted,
    type RulesProgress,
  } from "./bridge";
  import { removeSplashNow } from "./lib/splash";
  import CategoryList from "./lib/CategoryList.svelte";
  import FollowUpDialog from "./lib/FollowUpDialog.svelte";
  import SnoozeDialog from "./lib/SnoozeDialog.svelte";
  import { choiceHint, snoozeChoices } from "./lib/snooze";
  import { categoryStyle, keyOf, shownAll } from "./lib/categories";
  import { FOLLOW_UP_CHOICES, dateContext } from "./lib/followup";
  import AddAccount from "./lib/AddAccount.svelte";
  import CommandBar, { type Command, type SplitMenu } from "./lib/CommandBar.svelte";
  import { newMenuItems, newMenuUsable, newReason, type NewAvailability, type NewKind, type NewModule } from "./lib/newMenu";
  import { overflowItems, withOverflow } from "./lib/commandFit";
  import Composer from "./lib/Composer.svelte";
  import FloatingComposers from "./lib/FloatingComposers.svelte";
  import SettingsApp from "./settings/SettingsApp.svelte";
  import InPageReminders from "./reminders/InPageReminders.svelte";
  import { coalesce } from "./lib/coalesce";
  import * as dockState from "./lib/composerDock";
  import { loadFromGroups, type FromGroup } from "./lib/fromAccounts";
  import ContactsView, { type ContactsTarget } from "./lib/ContactsView.svelte";
  import ContextMenu, { type MenuItem } from "./lib/ContextMenu.svelte";
  import { accountMenu as buildAccountMenu, grouped as groupItems, bulkMenu, folderMenu as buildFolderMenu, messageMenu } from "./lib/contextMenus";
  import EmptyState from "./lib/EmptyState.svelte";
  import Calendar from "./calendar/Calendar.svelte";
  import MyDayPane from "./calendar/MyDayPane.svelte";
  import { HoverIntent, MYDAY_KEY, dockedListWidth, myDayPlace, overlayWidth, peekAllowed, readFlag, writeFlag, MYDAY_WIDTH, type PeekFrom } from "./calendar/myDay";
  import FailedChanges from "./lib/FailedChanges.svelte";
  import HelpTip from "./lib/HelpTip.svelte";
  import { refusedPim } from "./lib/refusedStore.svelte";
  import { countsByModule, unsavedTarget } from "./lib/refusedPim";
  import EmlViewer from "./lib/EmlViewer.svelte";
  import PrintView from "./lib/PrintView.svelte";
  import { printDocument } from "./lib/print";
  import { shownMessage } from "./lib/mailAddress";
  import { messagePrintDocument } from "./lib/printDoc";
  import { listedAttachments } from "./lib/attachmentList";
  import { exportProgressText } from "./lib/filesInOut";
  import SignInBanner from "./lib/SignInBanner.svelte";
  import UnsavedNotice from "./lib/UnsavedNotice.svelte";
  import { accountPage, detailsPage, errorKindOf, passwordPage, serverPage, signInNeeded, syncFailure, unsavedChanges, type AccountMailPage, type SyncFailure, type UnsavedChange } from "./lib/syncStatus";
  import ModuleRail, { type Module, type RailAccount } from "./lib/ModuleRail.svelte";
  import {
    accountColour,
    accountColourStyle,
    accountInitials,
    accountTitle,
    allInboxesUnread,
    ACCOUNT_COLOURS,
    COLOUR_NAMES,
    canHideAccount,
    collapseOthers,
    hiddenAccounts,
    moveAccount,
    reordered,
    inboxUnreadOf,
    isCollapsed,
    loadSections,
    mergeByAccount,
    ownAccounts,
    saveSections,
    sectionShown,
    setAllCollapsed,
    setCollapsed,
    wouldChange,
    type OfAccount,
    type Sections,
  } from "./lib/accounts";
  import { mailAccounts } from "./lib/subscriptions";
  import {
    MOVE_ONE_ACCOUNT,
    UNIFIED_VIEWS,
    accountsOf,
    archivePlan,
    emptyView,
    showsUnified,
    unifiedAccounts,
    unifiedCounts,
    NOT_UNREAD_ROLES,
    viewLabel,
    type UnifiedName,
  } from "./lib/unified";
  import Outbox from "./lib/Outbox.svelte";
  import { isLimited } from "./lib/quota";
  import { accountHeadLabel } from "./lib/accountHead";
  import AccountTitle from "./lib/AccountTitle.svelte";
  import QuotaRing from "./lib/QuotaRing.svelte";
  import { loadQuotaLine, saveQuotaLine } from "./lib/quotaPref";
  import { describeWhen, isScheduled } from "./lib/sendLater";
  import Reader from "./lib/Reader.svelte";
  import LinkWarningHost from "./lib/LinkWarningHost.svelte";
  import SelectionSummary from "./lib/SelectionSummary.svelte";
  import Toast from "./lib/Toast.svelte";
  import ReportProblem from "./lib/ReportProblem.svelte";
  import { notSentChoice, sentText, serverErrorChoice, signInChoice } from "./lib/reportProblem";
  import type { ComposerOpen, ProblemChoice } from "./bridge";
  import SkeletonRows from "./lib/SkeletonRows.svelte";
  import StatusBar from "./lib/StatusBar.svelte";
  import { loadPlacement, type SignaturePlacement } from "./lib/signature";
  import { refreshAppearance, savePref, type Prefs } from "./lib/prefs";
  import { setWeekStart } from "./calendar/dates";
  import { loadCalendarPrefs } from "./calendar/prefs";
  import { withZoom, zoomKey, zoomStep } from "./lib/textZoom";
  import MessageList from "./lib/MessageList.svelte";
  import BackfillRow from "./lib/BackfillRow.svelte";
  import { backfills, folderComplete, showsProgress, withCoverage } from "./lib/backfill";
  import { NOT_DOWNLOADED, searchHint, updatingText } from "./lib/offlineMail";
  import MoveDialog from "./lib/MoveDialog.svelte";
  import UploadDialog from "./lib/UploadDialog.svelte";
  import { accountCreatesFolders, canCreateSubfolder, canCreateTopLevel } from "./lib/folderCreate";
  import NewFolderDialog from "./lib/NewFolderDialog.svelte";
  import { POP_FOLDER_SLASH, folderPath, popDeleteQuestion, popEmptyQuestion, popForeverQuestion, rulesInto, rulesNotice } from "./lib/popFolders";
  import CopyDialog from "./lib/CopyDialog.svelte";
  import { acceptsCopy, canCopyFolder } from "./lib/copyFolder";
  import CreateRule from "./lib/CreateRule.svelte";
  import { folderPath as rulePath } from "./lib/createRule";
  import SearchFilterRow from "./lib/SearchFilterRow.svelte";
  import {
    addResults,
    effectiveScope,
    folderFilterShown,
    scopeChoices,
    scopePhrase,
    scopeTargets,
    serverFailedNote,
    targetFilters,
    withAccount,
    SCOPE_LABELS,
    type ScopeContext,
    type SearchScope,
  } from "./lib/searchScope";
  import SearchPim from "./lib/SearchPim.svelte";
  import { PIM_SEARCH_DELAY_MS, anyHits, noPimResults } from "./lib/pimSearch";
  import { latestOnly } from "./lib/liveSearch";
  import {
    type Favourite,
    isFavourite,
    loadFavourites,
    migrateFavourites,
    saveFavourites,
    shownFavourites,
    toggleFavourite,
    withoutRemovedAccounts,
  } from "./lib/favourites";
  import { dateRange, filtersActive, searchWords, type DatePreset } from "./lib/searchFilters";
  import AskDialog from "./lib/AskDialog.svelte";
  import ShareDialog from "./lib/ShareDialog.svelte";
  import { filterAfterOpen, liveFilter, paneAccounts, railClick } from "./lib/railFilter";
  import { isLinked, paneOrder, READ_ONLY_FOLDER, shareMenuLabel, type ShareKind } from "./lib/sharing";
  import {
    SORT_CHOICES,
    canDropFolder,
    canEditFolder,
    canEmpty,
    chooseSort,
    deletionQuestion,
    directionLabel,
    emptyQuestion,
    groupsByDay,
    loadListSort,
    loadSavedSearches,
    DEFAULT_SORT,
    nameProblem,
    saveListSort,
    saveSavedSearches,
    shownSearchFolders,
    UNREAD_MAIL,
    savedSearch,
    subtree,
    type SavedSearch,
  } from "./lib/housekeeping";
  import Icon from "./lib/Icon.svelte";
  import RoleIcon from "./lib/RoleIcon.svelte";
  import TreeTwisty from "./lib/TreeTwisty.svelte";
  import AccountTwisty from "./lib/AccountTwisty.svelte";
  import {
    combinedUnread,
    descendantIds,
    headerFolder,
    isOpen,
    loadOpenFolders,
    parentIds,
    revealFolder,
    saveOpenFolders,
    selectionAfterCollapse,
    setOpen,
    setSubtreeOpen,
    subtreeWouldChange,
    treeKey,
    visibleRows,
    type OpenFolders,
    type TreeRow,
  } from "./lib/folderTree";
  import { addressLabel, fileSize, initials, mailboxTree, readingDate } from "./lib/format";
  import { folderHint } from "./lib/folderNames";
  import { folderAt, reorderAt, startsRowDrag, trackRowDrag, type ReorderTarget } from "./lib/rowDrag";
  import { emptyFiltered, filterAccessibleName, filterButtonLabel, incompleteNote, listedState, noteRead, READ_FILTERS, releaseFolder, releaseMoved, type Held } from "./lib/readFilter";
  import { readMore, readPages, type Rows } from "./lib/listPages";
  import { conversationKey, recall, unreadOnOpen } from "./lib/threadView";
  import { memoryKey, loadLastOpened, pickOnOpen, rememberOpened } from "./lib/openFolder";
  import { clickSelection, emptyList, isMulti, readPlan, shownInSelection, viewMode, type ClickKeys, type Selection } from "./lib/mailview";
  import {
    PANE_LIMITS,
    STEP,
    STEP_LARGE,
    defaultWidths,
    fitWidths,
    listWidthWithoutFolders,
    loadWidths,
    maxWidth,
    resize,
    saveWidths,
    type Pane,
  } from "./lib/panes";
  import { IS_MAC, shortcutFor, shortcutLabel, type ShortcutAction } from "./lib/shortcuts";
  import { isMenuAction, menuState, type MenuAction } from "./lib/menuState";
  import { cycleRegions, regionKey } from "./lib/regions";
  import { STEP_OPEN_MS, extendSelection, nextAfterRemoval, selectAllRows, undoable, type LastUndo } from "./lib/listKeys";
  import { beginDragSelect, cancelDragSelect, dragTo, finishDragSelect, type DragKeys, type DragSession } from "./lib/dragSelect";
  import { visiblePoll } from "./lib/visiblePoll";
  import { keepIfSame } from "./lib/unchanged";

  const PAGE = 200;
  /** How often the outbox and refused changes are read from the store while
   * the window is visible; a local query (paused while hidden, card p2-35). */
  const OUTBOX_POLL_MS = 3000;
  /** With queue events (desktop), the outbox poll is only a safety net (card p2-37). */
  const OUTBOX_FALLBACK_MS = 60_000;
  /** How long after a sync opening the account syncs it again, when the shell cannot say (card p2-34). */
  const OPEN_SYNC_FRESH_MS = 60_000;
  /** Pause after typing before the server is asked; the store is searched at once (D111). */
  const SERVER_SEARCH_DELAY_MS = 200;

  let bridge = $state<CoreBridge | null>(null);
  let startError = $state<string | null>(null);
  /** Why the server's sign-in did not complete, shown on the sign-in page. */
  let signInError = $state<string | null>(null);
  /**
   * The accounts that provide mail, which everything about mail reads (D59);
   * `everyAccount` adds those without mail (calendar subscriptions) for the
   * Calendar module and the onboarding check.
   */
  let accounts = $state<Account[]>([]);
  let everyAccount = $state<Account[]>([]);
  /** Takes a fresh account list from the shell. */
  function setAccounts(list: Account[]) {
    everyAccount = list;
    accounts = mailAccounts(list);
    // Only accounts without mail: the Mail module would be empty.
    if (list.length > 0 && accounts.length === 0 && module === "mail") module = "calendar";
  }
  let account = $state<Account | null>(null);
  /** The open module of the rail: Mail, Calendar and Contacts are always offered (D50). */
  let module = $state<Module>("mail");
  /**
   * Every account's stored folders, for the folder pane (D50, slice 2); the
   * open account's live list is `mailboxes`, which is written back here.
   */
  let folderSets = $state<Record<number, Mailbox[]>>({});
  /** The stored Inbox unread count of each account, for the rail (D50); the open account's comes from its folders. */
  const inboxCounts = $derived(inboxUnreadOf(folderSets));
  /** The account sections of the folder pane the user collapsed or expanded (D50), a preference of the device. */
  let sections = $state<Sections>(loadSections(() => localStorage));
  /** The folders with subfolders the user opened (card ux-69), a preference of the device. */
  let openFolders = $state<OpenFolders>(loadOpenFolders(() => localStorage));
  /**
   * The account the rail filters Mail on, or null for every account (card
   * ux-47, D53). Kept for the app run, through Calendar and Contacts; `filter`
   * is the one that applies.
   */
  let railFilter = $state<number | null>(null);
  const filter = $derived(liveFilter(accounts, railFilter));
  // Opening a folder of another account by any other path clears the filter,
  // so the folder pane never hides the folder the window acts on.
  $effect(() => {
    const open = account?.id ?? null;
    untrack(() => (railFilter = filterAfterOpen(accounts, railFilter, open)));
  });
  /** The context menu of an account icon on the rail. */
  let accountMenu = $state<{ id: number; x: number; y: number } | null>(null);
  /** The folder pane's own menu (blank space, the All accounts header; card ux-42, D88); `hidden` lists the accounts hidden from the pane. */
  let paneMenu = $state<{ x: number; y: number; hidden: boolean } | null>(null);
  /** Something the Contacts module is asked to show (from the sender card). */
  let contactsTarget = $state<ContactsTarget | null>(null);
  /** Bumped after every sync, so Contacts reads its lists again. */
  let contactsVersion = $state(0);
  /** Bumped when Settings changed a calendar or contacts preference. */
  let pimPrefsVersion = $state(0);
  let offline = $state(typeof navigator !== "undefined" && !navigator.onLine);
  /** Appearance preferences, shared with the Settings window; see lib/prefs.ts. */
  let prefs = $state<Prefs>(refreshAppearance());
  let mailboxes = $state<Mailbox[]>([]);
  let mailboxId = $state<number | null>(null);
  /**
   * The unified view the list shows (card ux-38, D50), or null for a
   * folder. In a view `mailboxId` is null and `account` follows the
   * selected message, so commands of one account act on its account.
   */
  let view = $state<UnifiedName | null>(null);
  /** The one account a view covers: Unread Mail of that account (card ux-28, D87); null for the views of every account. */
  let viewOnly = $state<number | null>(null);
  /** The rows of the list. Raw, not a deep proxy: it is always replaced whole, and a
   * folder can hold 50,000 rows, which a deep proxy made slow to lay out (card p1-exit-01). */
  let emails = $state.raw<EmailRow[]>([]);
  let selected = $state<EmailRow | null>(null);
  /** Messages of the selected conversation, oldest first; empty for a single message. */
  let thread = $state<EmailRow[]>([]);
  /** Counts privacy changes; the conversation view renders its messages again on each. */
  let imagesEpoch = $state(0);
  /** One row per conversation instead of one per message (search results are always per message). */
  const grouped = $derived(prefs.conversations);
  let message = $state<Message | null>(null);
  let messageLoading = $state(false);
  let messageError = $state<string | null>(null);
  /** The message could not be loaded because its contents are not on this computer and the server is out of reach (card ux-36). */
  let messageNotDownloaded = $state(false);
  /** What each mail account downloads for offline use and how far it has come (card ux-36, D49). */
  let offlineMail = $state<Record<number, OfflineMail>>({});
  let offlineTimer: ReturnType<typeof setTimeout> | undefined;

  async function loadOfflineMail() {
    const b = bridge;
    if (!b) return;
    const read: Record<number, OfflineMail> = {};
    for (const a of accounts) {
      const o = await b.offlineMail(a.id).catch(() => null);
      if (o) read[a.id] = o;
    }
    offlineMail = read;
  }

  /** After a page of the background download or a sync: at most once a second. */
  function offlineSoon() {
    if (offlineTimer !== undefined) return;
    offlineTimer = setTimeout(() => {
      offlineTimer = undefined;
      void loadOfflineMail();
    }, 1000);
  }
  let syncing = $state(false);
  /** Which account the sync is at and how many new messages it found so far; shown in the status bar. */
  let syncProgress = $state<{ name: string; at: number; total: number; stored: number } | null>(null);
  /** Esc was pressed during a sync: it stops before the next account. */
  let syncStop = false;
  /** The version of this build, and the newer one the updater found (card ux-66; the flow is the one of Settings › About). */
  let appVersion = $state<string | null>(null);
  let updateOffer = $state<UpdateOffer | null>(null);
  let updateLater = $state(false);
  let updatePop = $state(false);
  let updateInstalling = $state<UpdateProgress | null | "start">(null);
  /** The shown folder's list has not been read from the store yet (skeleton rows, F33). */
  let listLoading = $state(true);
  let syncError = $state<SyncFailure | null>(null);
  let lastSync = $state<Date | null>(null);
  /** When this window last saw each account synced, for a shell without `syncDue` (card p2-34). */
  const syncedAt = new Map<number, number>();
  /** An account opened while a sync ran; it is checked once that sync ends (card p2-34). */
  let openedWhileSyncing: Account | null = null;
  let composing = $state<Draft | null>(null);
  // The web client composes in floating panels (card p3-04); the desktop keeps the inline composer and its windows.
  let dock = $state<dockState.Dock>(dockState.emptyDock);
  let docked = $state<Record<number, { draft: Draft; from: FromGroup[]; openWith?: ComposerOpen }>>({});
  let windowWidth = $state(1400);
  let fromGroups = $state<FromGroup[]>([]);
  /** The Outbox and refused changes of every account (D50). */
  let outbox = $state<OfAccount<OutboxItem>[]>([]);
  let failedChanges = $state<OfAccount<FailedChange>[]>([]);
  /** The name an Outbox item or unsaved change is marked with: none with one account. */
  const ownerName = (id: number): string | null =>
    accounts.length > 1 ? (accounts.find((a) => a.id === id)?.name ?? null) : null;
  /** Errors and refused changes as the mockup "mail-error" shows them (ux-03). */
  const unsaved = $derived(unsavedChanges(failedChanges, outbox, ownerName));
  /** The open account cannot sign in; its own waiting changes count. */
  const signInFailed = $derived(
    signInNeeded(
      syncError,
      outbox.filter((o) => o.accountId === account?.id),
      failedChanges.filter((f) => f.accountId === account?.id),
    ),
  );

  /** Report a problem (card ux-127): open, with the problem chosen in About. */
  let reportProblem = $state<{ about: ProblemChoice | null } | null>(null);
  /** A report queued while online: the toast says it was sent once the Outbox no longer lists it. */
  let pendingReport = $state<number | null>(null);
  /** Accounts that must sign in again: the open one's sync, and every account's waiting changes. */
  const signInAccounts = $derived(
    accounts
      .filter((a) =>
        signInNeeded(
          a.id === account?.id ? syncError : null,
          outbox.filter((o) => o.accountId === a.id),
          failedChanges.filter((f) => f.accountId === a.id),
        ),
      )
      .map((a) => a.id),
  );
  /** Accounts with a message not sent in the Outbox. */
  const notSentAccounts = $derived([...new Set(outbox.filter((o) => o.failed && o.sending).map((o) => o.accountId))]);

  function openReportProblem(about: ProblemChoice | null = null) {
    menu = null;
    moreMenu = null;
    reportProblem = { about };
  }

  /** From a calendar or address book server's error notice (card ux-80). */
  function openReportProblemFor(accountId: number) {
    const a = everyAccount.find((x) => x.id === accountId);
    openReportProblem(a ? serverErrorChoice(a) : null);
  }

  function reportSent(draftId: number) {
    reportProblem = null;
    if (offline) {
      toast = { text: sentText(true), icon: "check", seconds: 6 };
      return;
    }
    pendingReport = draftId;
    void refreshOutbox();
  }

  function retryUnsaved(item: UnsavedChange) {
    const retry = item.retry;
    void act(async () => {
      if (retry.kind === "change") await bridge!.retryChange(retry.accountId ?? account!.id, retry.operationId);
      else await bridge!.retryDraft(retry.draftId);
      await refreshOutbox();
      if (retry.kind === "change") await refresh();
    });
  }

  /** A sync the shell started by itself failed, or works again (ux-05). */
  function backgroundSync(event: SyncErrorEvent) {
    if (account?.id !== event.accountId || syncing) return;
    syncError = event.error;
  }

  /** Changes not saved in every module and account: the status bar's count (card ux-87). */
  const unsavedCount = $derived(unsaved.length + refusedPim.items.length);
  /** The status bar's menu when changes not saved are in several modules. */
  let unsavedMenu = $state<{ module: "mail" | "calendar" | "contacts"; count: number }[] | null>(null);
  /** "n changes not saved" in the status bar: the module's notice, or a menu of modules (mockup `mail-changes-refused-menu`). */
  async function showAnyUnsaved() {
    const open = module === "calendar" || module === "contacts" ? module : "mail";
    const t = unsavedTarget(countsByModule(refusedPim.items, unsaved.length), open);
    if (t.kind === "menu") unsavedMenu = t.modules;
    else if (t.kind === "focus") await showUnsavedIn(t.module);
  }
  async function showUnsavedIn(where: "mail" | "calendar" | "contacts") {
    unsavedMenu = null;
    if (where === "mail") return showUnsaved();
    module = where;
    await tick();
    // The module shows its notice once it has read its lists.
    for (let i = 0; i < 10; i++) {
      const notice = document.getElementById(`refused-${where}`);
      if (notice) {
        notice.scrollIntoView({ block: "nearest" });
        notice.focus();
        return;
      }
      await new Promise((r) => setTimeout(r, 50));
    }
  }
  /** Reads the refused calendar and contacts changes of every account again. */
  async function loadRefused() {
    if (!bridge) return;
    await refusedPim.load(bridge, everyAccount.map((a) => a.id)).catch(() => {});
  }

  /** "Couldn't save" in the folder pane: the list, with its notice in view and focused. */
  async function showUnsaved() {
    module = "mail";
    viewing = false;
    foldersOpen = false;
    await tick();
    const notice = document.getElementById("unsaved-changes");
    notice?.scrollIntoView({ block: "nearest" });
    notice?.focus();
  }

  /** "<account>: sign-in needed" in the status bar: the Mail module with the banner in view, its button focused (ux-06). */
  async function showSignIn() {
    module = "mail";
    // The one-pane layout shows the banner with the reading pane.
    if (mode.single && selected) viewing = true;
    await tick();
    const banner = document.querySelector<HTMLElement>(".signin-banner");
    banner?.scrollIntoView({ block: "nearest" });
    banner?.querySelector<HTMLElement>("button")?.focus();
  }

  function discardUnsaved(item: UnsavedChange) {
    const d = item.discard;
    void act(async () => {
      if (d.kind === "change") await bridge!.dismissChange(d.accountId ?? account!.id, d.operationId);
      else await bridge!.discardDraft(d.draftId);
      await refreshOutbox();
    });
  }
  let autoReplies = $state<AutoRepliesState | null>(null);
  let signatureState = $state<SignatureState>({ pending: [], error: null });
  let signaturePlacement = $state<SignaturePlacement>(loadPlacement());
  let rulesState = $state<RulesState | null>(null);
  let actionError = $state<string | null>(null);
  let query = $state("");
  /** The text the list shows results for; null when it shows a folder. */
  let searched = $state<string | null>(null);
  /** The filter row's choices; they apply to every search (card p2-20). */
  let filters = $state<SearchFilters>({});
  let filtersOpen = $state(true);
  /** Bumped to reset the filter row's own fields. */
  let filterEpoch = $state(0);
  let searchingServer = $state(false);
  let searchNote = $state<string | null>(null);
  /** The coverage hint under the search results (card ux-36). */
  const searchCoverage = $derived(
    searched === null ? null : searchHint(account ? (offlineMail[account.id] ?? null) : null, offline, bridge?.backfillOnScroll ?? false),
  );
  /** The status bar's account of the message lists still downloading. */
  const updating = $derived(updatingText(accounts.map((a) => offlineMail[a.id] ?? null)));
  let loadingOlder = $state(false);
  /** The list length at which asking for older messages gave nothing or failed; stops the list asking again until something changes. */
  let exhaustedAt = $state<number | null>(null);
  /** The last page read of the open folder or view was full, so the store may have more after it (card ux-130). */
  let moreRows = $state(false);
  /** Search results only a server found; the store's own search does not list them. */
  const serverFound = new Set<number>();
  let list = $state<MessageList | null>(null);
  let confirmDestroy = $state(false);
  /** The open context menu: where, for which message, and whether it shows the folder list. */
  let menu = $state<{
    row: EmailRow;
    x: number;
    y: number;
    moving: boolean;
    bulk?: boolean;
    /** The Categorize or Follow up list in place of the actions (card p4-23). */
    sub?: "categorize" | "followup" | "snooze";
  } | null>(null);
  /** The account's master list of categories on this device (card p4-23). */
  let categoryList = $state<CategoryDef[]>([]);
  /** The "All categories…" dialog. */
  let categoriesDialog = $state(false);
  /** The follow-up menu's Custom… dialog, for these rows. */
  let followUpDialog = $state<EmailRow[] | null>(null);
  /** The Follow up box opens with the reminder on (Ctrl+= and Add reminder…, card ux-22). */
  let followReminder = $state(false);
  /** The Snooze menu's "Choose a date…" dialog, for these rows (card ux-56). */
  let snoozeDialog = $state<EmailRow[] | null>(null);
  /** The menu of the More command. */
  let moreMenu = $state<{ x: number; y: number; anchor: HTMLElement; hidden: Command[] } | null>(null);
  /** The message being dragged to a folder, and the folder it is over. */
  /** The device's favourites, in the order added (card p2-18; across accounts since ux-42, D56). */
  let favouriteList = $state<Favourite[]>([]);
  let favouritesRead = false;
  /** The context menu of a row of the All accounts section (a favourite to add or remove). */
  let viewMenu = $state<{ x: number; y: number; name: UnifiedName } | null>(null);
  let favouritesOpen = $state(true);
  /** The "All accounts" section of the folder pane is expanded (D50). */
  let unifiedOpen = $state(true);
  /** The context menu of a folder. */
  let folderMenu = $state<{ x: number; y: number; mailbox: Mailbox } | null>(null);
  /** The Share dialog's object (cards p4-16, p4-17). */
  let shareTarget = $state<{ kind: ShareKind; id: number; accountId: number; name: string } | null>(null);

  function openShare(kind: ShareKind, id: number, name: string) {
    if (account) shareTarget = { kind, id, accountId: account.id, name };
  }
  /** The order of the message list (card p4-19), a per-installation preference. */
  let listSort = $state<ListSort>(loadListSort(() => localStorage));
  let sortMenu = $state<{ x: number; y: number } | null>(null);
  /** The read-state filter of the open list and its menu (card ux-20, D57). It resets to All when a folder or view is opened and is never stored. */
  let readFilter = $state<ReadFilter>("all");
  let filterMenu = $state<{ x: number; y: number } | null>(null);
  /** Messages the user read (or marked unread, under Read) in a list by read state: they stay in it until the user leaves it (card ux-132, D114). */
  const heldRows: Held = new Map();
  /** A question in a small dialog: a confirmation or a name; `run` does the work. */
  let ask = $state<{
    title: string;
    text?: string;
    /** A notice in a box under the text (card p6-03: the rules that file into a folder). */
    notice?: string | null;
    /** A last line in bold, such as "This can't be undone." */
    warning?: string | null;
    /** Cancel has the focus although the button is not red. */
    focusCancel?: boolean;
    field?: { label: string; value: string } | null;
    action: string;
    danger?: boolean;
    error?: string | null;
    busy?: boolean;
    run: (value: string) => Promise<void>;
  } | null>(null);
  /** The folder the Move folder dialog is open for. */
  let folderMoveDialog = $state<Mailbox | null>(null);
  /** New folder on an account whose folders are on this computer (card p6-03): where it opens. */
  let newFolder = $state<{ accountId: number; parentId: number | null } | null>(null);
  /** The folder being dragged onto another (card p4-19). */
  let draggingFolder = $state<Mailbox | null>(null);
  /** The other account whose header a dragged folder would be copied to (card ux-61). */
  let dropCopyAccount = $state<number | null>(null);
  /** The Copy to account dialog (card ux-61, D66): the folder, its account, and the target a drop chose. */
  let copyDialog = $state<{
    folder: Mailbox;
    source: number;
    account: number | null;
    parent: number | null;
    error: string | null;
    busy: boolean;
  } | null>(null);
  /** Saved searches of the open account, Flagged first, and the one shown. */
  let savedSearches = $state<SavedSearch[]>([]);
  let searchesOpen = $state(true);
  let activeSaved = $state<string | null>(null);
  let savedMenu = $state<{ x: number; y: number; search: SavedSearch; of: Account } | null>(null);
  /** The date choice of the filter row, so a saved search keeps "past 7 days" rather than dates. */
  let datePreset = $state<DatePreset>("any");
  /** The search scope the user chose (D68); null for the default of what is shown. */
  let scopeChoice = $state<SearchScope | null>(null);
  /** Where the shown search looked, and the account it was started from (D68). */
  let searchTargets = $state.raw<SearchTarget[]>([]);
  let searchHome = $state<number | null>(null);
  /** The message the Move to folder dialog is open for (card p2-22). */
  let moveDialog = $state<EmailRow | null>(null);
  /** The Go to folder dialog is open (Ctrl+Y, card ux-23). */
  let goToDialog = $state(false);
  /** What Cmd/Ctrl+Z undoes (card ux-17); kept after the notice hides, see `lib/listKeys.ts`. */
  let lastUndo: LastUndo | null = null;

  async function loadCategories() {
    if (!bridge || !account) return;
    try {
      categoryList = await bridge.getCategoryList(account.id);
    } catch {
      categoryList = [];
    }
  }

  async function saveCategories(list: CategoryDef[]) {
    if (!bridge || !account) return;
    await bridge.setCategoryList(account.id, list);
    categoryList = list;
    void bridge.settingsChanged("mail");
  }

  /** The rows a Categorize or Follow up choice acts on: the selection when the menu was opened on one of its rows. */
  function menuRows(row: EmailRow): EmailRow[] {
    return multi && selection.ids.includes(row.id) ? selectedRows : [row];
  }

  /** Adds a category to every row (`on`) or removes it; queued. */
  function changeCategory(rows: EmailRow[], name: string, on: boolean) {
    return change(async (b) => {
      for (const r of rows) await b.setCategory(r.id, name, on);
    });
  }

  /** Sets the follow-up of every row; quick choices take the reminder setting. */
  function changeFollowUp(rows: EmailRow[], target: FollowUpTarget) {
    const context = dateContext(new Date(), prefs.followUpReminders);
    return change(async (b) => {
      for (const r of rows) await b.setFollowUp(r.id, target, context);
    });
  }

  /** Opens the Categorize or Follow up list under a button of the reading pane. */
  function openSubMenu(row: EmailRow, anchor: HTMLElement, sub: "categorize" | "followup" | "snooze") {
    const at = below(anchor);
    menu = { row, x: at.x, y: at.y, moving: false, sub };
  }
  /** The message the Create rule dialog is based on (card p2-23). */
  let ruleDialog = $state<EmailRow | null>(null);
  let dragging = $state<EmailRow | null>(null);
  /** The messages a drag carries: the selection when it began on one of its rows, else that row. */
  let draggingRows = $state<EmailRow[]>([]);
  let dropTarget = $state<number | null>(null);
  let searchBox = $state<HTMLInputElement | null>(null);
  /** Events and contacts found by the shared search (card p3-new-01), shown in a panel under the field. */
  let pimResults = $state<PimSearchResults>(noPimResults);
  let pimSearching = $state(false);
  let pimOpen = $state(false);
  let pimTimer: ReturnType<typeof setTimeout> | undefined;
  let pimSerial = 0;
  /** Rows chosen with Cmd/Ctrl or Shift; two or more replace the reading pane with a summary. */
  let selection = $state<Selection>({ ids: [], anchor: null });
  /**
   * Press and drag to select (card ux-109): the range being dragged and its
   * rows. The selection itself changes only on release, so the reading pane
   * stays and Escape needs nothing to undo.
   */
  let dragSel: DragSession | null = null;
  let dragIds = $state<number[] | null>(null);
  /** Single-pane layouts: the reading pane is showing, behind a Back button. */
  let viewing = $state(false);
  /** The follow-up keys of macOS (Ctrl+1 to Ctrl+5, Ctrl+0) and the quick choice each sets. */
  const FOLLOW_KEYS = new Map<ShortcutAction, "today" | "tomorrow" | "thisWeek" | "nextWeek" | "noDate" | "complete">([
    ["followToday", "today"],
    ["followTomorrow", "tomorrow"],
    ["followThisWeek", "thisWeek"],
    ["followNextWeek", "nextWeek"],
    ["followNoDate", "noDate"],
    ["followComplete", "complete"],
  ]);
  /** The folder pane is open as a flyout. */
  let foldersOpen = $state(false);
  /** The notice with an Undo button after a move or delete. */
  let toast = $state<{ text: string; undo?: () => void; seconds?: number; actionLabel?: string; icon?: "check" } | null>(null);
  /** A message file open in the viewer (card p4-20). */
  let eml = $state<EmlFile | null>(null);
  /** A file is being dragged over the window. */
  let dropOver = $state(false);
  /** Bumped to ask the Calendar module to print its view. */
  let calendarPrint = $state(0);
  /** A New event or New meeting from outside the Calendar module (the tray menu, card ux-107; the New menu, card ux-120); Calendar takes it once loaded. */
  let newEventRequest = $state<{ meeting: boolean } | null>(null);
  let stopFileDrop: (() => void) | undefined;
  let stopExport: (() => void) | undefined;
  let readTimer: ReturnType<typeof setTimeout> | undefined;
  let stopOutboxPoll: (() => void) | undefined;
  let stopQueueChanged: (() => void) | undefined;
  /** Wakes snoozed mail in the web client (card ux-56); the desktop shell has its own timer. */
  let snoozePoll: ReturnType<typeof setInterval> | undefined;
  let stopMailChanged: (() => void) | undefined;
  let stopCoverage: (() => void) | undefined;
  let stopAccountsChanged: (() => void) | undefined;
  let stopPimChanged: (() => void) | undefined;
  let stopMenuCommand: (() => void) | undefined;
  let stopSyncError: (() => void) | undefined;
  let stopRulesSorted: (() => void) | undefined;
  let stopRulesProgress: (() => void) | undefined;
  /** "Running rules · 12 of 23" while Run rules now sends its changes (card p5-14). */
  let rulesProgress = $state<RulesProgress | null>(null);
  /** "Rules moved N new messages" (card p5-14): shown for a minute, or until the next sync. */
  let rulesSorted = $state<RulesSorted | null>(null);
  let rulesSortedTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    // The next sync takes the line away.
    if (syncing) untrack(() => (rulesSorted = null));
  });
  function showRulesSorted(sorted: RulesSorted) {
    clearTimeout(rulesSortedTimer);
    rulesSorted = sorted;
    rulesSortedTimer = setTimeout(() => (rulesSorted = null), 60_000);
  }
  let stopUpdateProgress: (() => void) | undefined;
  let updateSchedule: Scheduler | undefined;
  let stopSettingsChanged: (() => void) | undefined;
  let stopComposerClosed: (() => void) | undefined;
  let stopReminderOpen: (() => void) | undefined;
  let stopOpenMessage: (() => void) | undefined;
  let stopTrayCommand: (() => void) | undefined;
  /** An event the Reminders window asked to show; `at` tells repeated requests apart. */
  let eventToShow = $state<{ eventId: number; recurrenceId: string | null; at: number } | null>(null);
  /** A day the calendar peek or My Day asked Calendar to show (card ux-118). */
  let dayToShow = $state<{ day: number; at: number } | null>(null);
  /** Bumped when a sync changed the store: the peek and My Day read again. */
  let calendarVersion = $state(0);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  /** Increases with every keystroke and search, so a late server answer to an older text is dropped. */
  let searchSerial = 0;
  /** Increases when a search is left or started afresh (filters, scope), so local results asked before are dropped. */
  let searchEpoch = 0;
  /** The store is searched as the user types, one query at a time, the newest text next (D111). */
  const typedSearch = latestOnly((asked: { text: string; epoch: number }) => showLocal(asked.text, asked.epoch, true));
  /** The store's search failed, so its message stays and the server is not asked. */
  let localFailed = false;
  /** What `typedSearch` last found nothing for, shown when the typing stops. */
  let heldSearch: string | null = null;

  $effect(() => {
    savedSearches = account ? loadSavedSearches(() => localStorage, account.id) : [];
  });

  // The device's favourites are read once the accounts are known, which also
  // joins the old per-account lists; entries of removed accounts then drop out (D56).
  $effect(() => {
    if (accounts.length === 0) return;
    if (!favouritesRead) {
      favouritesRead = true;
      favouriteList = migrateFavourites(
        () => localStorage,
        paneOrder([...accounts]).map((a) => a.id),
      );
    }
    const kept = withoutRemovedAccounts(
      favouriteList,
      accounts.map((a) => a.id),
    );
    if (kept !== favouriteList) {
      favouriteList = kept;
      saveFavourites(() => localStorage, kept);
    }
  });

  function toggleFavouriteEntry(f: Favourite) {
    favouriteList = toggleFavourite(favouriteList, f);
    saveFavourites(() => localStorage, favouriteList);
  }

  function toggleFolderFavourite(id: number) {
    if (account) toggleFavouriteEntry({ account: account.id, folder: id });
  }

  /** Rows are conversations: in a folder and in All Inboxes; Unread and Flagged list messages. */
  const conversational = $derived(grouped && searched === null && (view === null || view === "inboxes"));
  /** The accounts the unified views cover (D50): the user's own, in order. */
  const included = $derived(unifiedAccounts(accounts));
  /** The accounts the open view lists: one for Unread Mail, else every included account. */
  const viewAccounts = $derived(view !== null && viewOnly !== null ? [viewOnly] : included);
  /** The "All accounts" section: two or more own accounts, in a shell that stores every folder (not the web client). */
  const showUnified = $derived(bridge?.unifiedViews === true && showsUnified(accounts));
  /** What decides the search scope's choices (D68): the account the search started from, not the one a row made current. */
  const scopeContext = $derived<ScopeContext>({
    view,
    mailboxId: view === null ? mailboxId : null,
    accountId: searched !== null && searchHome !== null ? searchHome : (account?.id ?? null),
    allOffered: showUnified && filter === null,
    viewOnly: view !== null ? viewOnly : null,
  });
  const scopeOptions = $derived(scopeChoices(scopeContext).map((value) => ({ value, label: SCOPE_LABELS[value] })));
  const scope = $derived(effectiveScope(scopeChoice, scopeContext));
  /** The list holds rows of several accounts: a unified view, or a search across accounts (D68). */
  const listAcross = $derived(searched !== null ? new Set(searchTargets.map((t) => t.accountId)).size > 1 : view !== null && viewOnly === null);
  const viewCounts = $derived(
    unifiedCounts(account && mailboxes.length > 0 ? { ...folderSets, [account.id]: mailboxes } : folderSets, included),
  );
  /** The stored folders of every account, the open account's live list included. */
  const unreadFolders = $derived(account && mailboxes.length > 0 ? { ...folderSets, [account.id]: mailboxes } : folderSets);
  const tree = $derived(mailboxTree(mailboxes));
  /** The accounts the folder pane shows: all, or the filtered one with its linked accounts (D53). */
  const shownAccounts = $derived(paneAccounts(accounts, filter));
  /** Favourites and Search folders span the accounts shown; view entries only where the All accounts section is (D56). */
  const FAVOURITES_HELP = "Right-click a folder and choose Add to Favourites. Right-click a favourite to remove it.";
  const favouriteRows = $derived(shownFavourites(favouriteList, shownAccounts, foldersOf, showUnified && filter === null));
  const searchRows = $derived(
    shownSearchFolders(
      shownAccounts,
      (id) => (id === account?.id ? savedSearches : loadSavedSearches(() => localStorage, id)),
      showUnified && filter === null,
    ),
  );
  /** Rows carry their account (colour bar, name) with two or more accounts. */
  const markRows = $derived(accounts.length > 1);
  const highlightWords = $derived(searched === null ? [] : searchWords(searched));
  const currentMailbox = $derived(mailboxes.find((m) => m.id === mailboxId) ?? null);
  const archiveId = $derived(mailboxes.find((m) => m.role === "archive")?.id ?? null);
  const inboxUnread = $derived(mailboxes.find((m) => m.role === "inbox")?.unread ?? 0);
  const unreadByAccount = $derived(
    account && mailboxes.length > 0 ? { ...inboxCounts, [account.id]: inboxUnread } : inboxCounts,
  );
  /** The Mail badge: every own account's Inbox (D50). */
  const allUnread = $derived(allInboxesUnread(accounts, unreadByAccount));
  /** One icon per own account, none with one account (D50). */
  const railAccounts = $derived.by((): RailAccount[] => {
    const own = ownAccounts(accounts);
    if (own.length < 2) return [];
    return own.map((a) => ({
      id: a.id,
      initials: accountInitials(a),
      title: accountTitle(a),
      colour: accountColour(accounts, a.id),
      unread: unreadByAccount[a.id] ?? 0,
      current: filter === a.id,
    }));
  });

  /** Reads the folders of every account from the store (all, or one), for the folder pane and the rail (D50). */
  async function loadFolderSets(only?: number) {
    if (!bridge) return;
    const b = bridge;
    const list = accounts.filter((a) => only === undefined || a.id === only);
    const read = await Promise.all(list.map(async (a) => [a.id, await b.listMailboxes(a.id).catch(() => null)] as const));
    const next: Record<number, Mailbox[]> = only === undefined ? {} : { ...folderSets };
    if (only === undefined) for (const a of accounts) if (folderSets[a.id]) next[a.id] = folderSets[a.id]!;
    for (const [id, boxes] of read) if (boxes) next[id] = boxes;
    folderSets = next;
  }

  /** The folders shown in an account's section: the open account's live list, the stored one of the others. */
  function foldersOf(id: number): Mailbox[] {
    return id === account?.id ? mailboxes : (folderSets[id] ?? []);
  }

  /** The tooltip of a folder row: its account where rows are marked, then where its shown name comes from (card ux-28, D87). */
  function folderTitle(m: Mailbox, owner: Account | null, marked: boolean): string | undefined {
    const lines: string[] = [];
    if (marked && owner) lines.push(`${owner.name} · ${owner.username}`);
    const hint = folderHint(m, owner ? foldersOf(owner.id) : mailboxes);
    if (hint) lines.push(hint);
    return lines.length > 0 ? lines.join("\n") : undefined;
  }

  /** New folder (card p6-03): opens the dialog for the account, under `parentId` or at the top. */
  async function openNewFolder(a: Account, parentId: number | null) {
    if (parentId === null ? !canCreateTopLevel(a) : !accountCreatesFolders(a)) return;
    if (a.id !== account?.id) await openAccount(a, parentId);
    newFolder = { accountId: a.id, parentId };
  }

  /** Creates the folder through the queue, then shows it; a refusal stays in the dialog. */
  async function createFolder(a: Account, name: string, parentId: number | null) {
    if (!bridge) return;
    const made = await bridge.createMailbox(a.id, name, parentId);
    newFolder = null;
    await refresh();
    await selectFolder(a, made.id);
  }

  /**
   * Opens or closes a folder and remembers it (card ux-69). When the open
   * folder is inside one being closed, the closed folder becomes the open one.
   */
  function toggleFolder(m: Mailbox, value: boolean, owner: Account | null = account) {
    openFolders = setOpen(openFolders, m.id, value);
    saveOpenFolders(() => localStorage, openFolders);
    if (!value && owner && owner.id === account?.id && descendantIds(mailboxes, m.id).has(mailboxId ?? -1)) void selectMailbox(m.id);
  }

  // Choosing a folder from a search, Go to folder or a notice opens the folders above it.
  $effect(() => {
    const id = mailboxId;
    const list = mailboxes;
    if (id === null) return;
    untrack(() => {
      const next = revealFolder(openFolders, list, id);
      if (next !== openFolders) {
        openFolders = next;
        saveOpenFolders(() => localStorage, openFolders);
      }
    });
  });

  /** A closed folder under the pointer during a drag opens after a second, to drop into a subfolder. */
  const DWELL_MS = 1000;
  let dwell: { id: number; timer: ReturnType<typeof setTimeout> } | null = null;
  function dwellOver(id: number | null) {
    if (dwell !== null && dwell.id === id) return;
    if (dwell !== null) clearTimeout(dwell.timer);
    dwell = null;
    if (id === null) return;
    const owner = ownerOf(id);
    if (owner === null) return;
    const boxes = foldersOf(owner);
    const m = boxes.find((x) => x.id === id);
    if (!m || isOpen(openFolders, id) || !boxes.some((x) => x.parentId === id)) return;
    dwell = {
      id,
      timer: setTimeout(() => {
        dwell = null;
        openFolders = setOpen(openFolders, id, true);
        saveOpenFolders(() => localStorage, openFolders);
      }, DWELL_MS),
    };
  }

  /** Expands or collapses every section the pane shows, linked accounts included, and remembers it (card ux-42, D88). */
  function setAllSections(collapsed: boolean) {
    sections = setAllCollapsed(sections, shownAccounts, collapsed);
    saveSections(() => localStorage, sections);
  }

  /** Items for Expand all accounts and Collapse all accounts, dimmed when they would change nothing. */
  function expandCollapseItems(separator = false): MenuItem[] {
    return [
      { label: "Expand all accounts", separator, disabled: !wouldChange(sections, shownAccounts, false), onselect: () => setAllSections(false) },
      { label: "Collapse all accounts", disabled: !wouldChange(sections, shownAccounts, true), onselect: () => setAllSections(true) },
    ];
  }

  const HIDDEN_NOTICE_KEY = "nomailer.hiddenNoticeSeen";

  /**
   * Hides an account from the folder pane (card ux-42, D88): at once, without
   * asking. The first time, a notice says how to get it back, with Undo. A
   * local preference of the device, stored and read back; the other windows
   * hear of it.
   */
  async function hideAccount(a: Account) {
    if (!bridge) return;
    await setInPane(a.id, false);
    let seen = true;
    try {
      seen = localStorage.getItem(HIDDEN_NOTICE_KEY) === "1";
      if (!seen) localStorage.setItem(HIDDEN_NOTICE_KEY, "1");
    } catch {
      // The notice then shows again next time.
    }
    if (!seen) {
      toast = {
        text: `${a.name} is hidden. Right-click the folder pane to show it.`,
        seconds: 5,
        undo: () => {
          toast = null;
          void setInPane(a.id, true);
        },
      };
    }
  }

  /** Shows or hides an account in the folder pane and reads the accounts back. */
  async function setInPane(id: number, inPane: boolean) {
    if (!bridge) return;
    await act(async () => {
      await bridge!.setAccountInPane(id, inPane);
      setAccounts(await bridge!.listAccounts());
    });
  }

  /** The menu of the folder pane's blank space and its All accounts header; "Show hidden accounts ›" swaps in the list of hidden accounts. */
  const paneMenuItems = $derived.by((): MenuItem[] => {
    const m = paneMenu;
    if (!m) return [];
    const hidden = hiddenAccounts(accounts);
    const done = (f: () => void) => () => {
      paneMenu = null;
      f();
    };
    if (m.hidden) {
      return [
        ...hidden.map((a) => ({
          label: a.name === a.username ? a.name : `${a.name} · ${a.username}`,
          dot: `--c: var(--cal-${accountColour(accounts, a.id) ?? 1});`,
          onselect: done(() => void setInPane(a.id, true)),
        })),
        ...(hidden.length >= 2
          ? [
              {
                label: "Show all",
                separator: true,
                onselect: done(() => void act(async () => {
                  for (const a of hidden) await bridge!.setAccountInPane(a.id, true);
                  setAccounts(await bridge!.listAccounts());
                })),
              },
            ]
          : []),
      ];
    }
    return groupItems(
      expandCollapseItems(),
      [hidden.length > 0 && { label: "Show hidden accounts ›", onselect: () => (paneMenu = { ...m, hidden: true }) }],
      [{ label: "Account settings…", onselect: done(() => openSettings("accounts")) }],
    );
  });

  /** Collapses or expands an account's section and remembers it. */
  function toggleSection(a: Account, collapsed = !isCollapsed(sections, a)) {
    sections = setCollapsed(sections, a.id, collapsed);
    saveSections(() => localStorage, sections);
  }

  /**
   * A click, Enter or Space on an account header (card ux-124): opens the
   * account's Inbox, or the first folder of an account without one, and
   * expands a collapsed section; an expanded one stays expanded. Only the
   * chevron collapses. An account without folders only expands.
   */
  async function openAccountHeader(a: Account) {
    if (isCollapsed(sections, a)) toggleSection(a, false);
    const id = headerFolder(foldersOf(a.id));
    if (id === null) return;
    if (a.id === account?.id && mailboxId === id && view === null && searched === null) return;
    await selectFolder(a, id);
  }

  /**
   * Opens or closes every folder with subfolders in the subtree of `root`
   * (all of `a`'s folders when null) and remembers it (card ux-124). Closing
   * around the open folder selects the folder that stays visible, as closing
   * one folder does (card ux-69).
   */
  function setFolderSubtree(a: Account, root: number | null, value: boolean) {
    const boxes = foldersOf(a.id);
    openFolders = setSubtreeOpen(openFolders, boxes, root, value);
    saveOpenFolders(() => localStorage, openFolders);
    if (value || a.id !== account?.id || view !== null) return;
    const next = selectionAfterCollapse(boxes, root, mailboxId);
    if (next !== null) void selectMailbox(next);
  }

  /**
   * A folder of any account was chosen: the window now acts on that folder's
   * account (D50). Another account's folder opens it at that folder.
   */
  async function selectFolder(a: Account, id: number) {
    if (account?.id === a.id) await selectMailbox(id);
    else await openAccount(a, id);
  }

  /** A module on the rail: Mail in Mail shows every account again; elsewhere Mail returns to the filter (D53). */
  function railModule(m: Module) {
    closePeek(false);
    const next = railClick({ module, filter }, m);
    module = next.module;
    railFilter = next.filter;
  }

  /**
   * An account icon on the rail (card ux-47, D53): Mail filtered on that
   * account, from any module. Its Inbox opens unless a folder of the
   * account, or of a linked account under it, is already selected.
   */
  async function railAccount(id: number) {
    const a = accounts.find((x) => x.id === id);
    if (!a) return;
    if (isCollapsed(sections, a)) toggleSection(a, false);
    const root = account ? (account.parentId ?? account.id) : null;
    // The filter is set before the account opens: opening it with the old
    // filter in place would clear that filter first (the effect above), and
    // Mail would show as selected for a moment.
    const next = railClick({ module, filter }, { account: id });
    module = next.module;
    railFilter = next.filter;
    if (root !== id || view !== null) {
      const inbox = foldersOf(id).find((m) => m.role === "inbox");
      await openAccount(a, inbox?.id);
    }
    await tick();
    document.querySelector("#pane-folders .tree")?.scrollTo({ top: 0 });
  }

  const accountMenuItems = $derived.by((): MenuItem[] => {
    const m = accountMenu;
    const a = m ? accounts.find((x) => x.id === m.id) : undefined;
    if (!m || !a) return [];
    const done = (f: () => void) => () => {
      accountMenu = null;
      f();
    };
    const own = ownAccounts(accounts).map((x) => x.id);
    const place = own.indexOf(a.id);
    const current = accountColour(accounts, a.id);
    const boxes = foldersOf(a.id);
    const hasParents = parentIds(boxes, null).length > 0;
    return buildAccountMenu({
      name: a.name,
      folders: sectionShown(accounts, a)
        ? {
            expand: hasParents && (isCollapsed(sections, a) || subtreeWouldChange(openFolders, boxes, null, true)),
            collapse: subtreeWouldChange(openFolders, boxes, null, false),
          }
        : null,
      expandCollapse:
        sectionShown(accounts, a) && filter === null
          ? expandCollapseItems().map((i) => ({ ...i, onselect: done(i.onselect) }))
          : [],
      markReadDisabled: (unreadByAccount[a.id] ?? 0) === 0,
      canNewFolder: canCreateTopLevel(a),
      newHint: shortcutLabel("newFolder", IS_MAC),
      // Switch the account off in the folder pane, or on again from its rail icon (card ux-42, D88).
      pane:
        a.inPane === false
          ? { label: "Show in folder pane", onselect: done(() => void setInPane(a.id, true)) }
          : filter === null && canHideAccount(accounts, a.id)
            ? { label: "Hide from folder pane", onselect: done(() => void hideAccount(a)) }
            : null,
      quota: {
        checked: quotas[a.id] !== undefined && quotaLineOn[a.id] !== false,
        disabled: quotas[a.id] === undefined,
        onselect: done(() => setQuotaLine(a.id, quotaLineOn[a.id] === false)),
      },
      colours:
        accounts.length < 2
          ? null
          : ACCOUNT_COLOURS.map((c, i) => ({
              label: COLOUR_NAMES[i] ?? `Colour ${c}`,
              // Colour is local to this device (D50): no queue, no server write.
              checked: current === c,
              dot: `--c: var(--cal-${c});`,
              onselect: done(() => void setColour(a.id, c)),
            })),
      place:
        place < 0 || own.length < 2
          ? null
          : {
              first: place === 0,
              last: place === own.length - 1,
              up: done(() => void reorderAccounts(moveAccount(own, a.id, -1))),
              down: done(() => void reorderAccounts(moveAccount(own, a.id, 1))),
            },
      run: {
        markRead: done(() => askMarkAccountRead(a)),
        newFolder: done(() => void openNewFolder(a, null)),
        expandFolders: done(() => {
          if (isCollapsed(sections, a)) toggleSection(a, false);
          setFolderSubtree(a, null, true);
        }),
        collapseFolders: done(() => setFolderSubtree(a, null, false)),
        collapseOthers: done(() => {
          sections = collapseOthers(sections, accounts, a.id);
          saveSections(() => localStorage, sections);
        }),
        settings: done(() => openSettings("accounts")),
      },
    });
  });

  /**
   * An icon was dragged to a new place (D50): the order is a local
   * preference, stored at once and read back; the other windows hear of it.
   */
  async function reorderAccounts(ids: number[]) {
    if (!bridge) return;
    const place = (id: number) => {
      const own = accounts.find((a) => a.id === id);
      const parent = own?.parentId ?? id;
      const i = ids.indexOf(parent);
      return i < 0 ? ids.length : i;
    };
    accounts = [...accounts].sort((a, b) => place(a.id) - place(b.id));
    await act(async () => {
      await bridge!.setAccountOrder(ids);
      setAccounts(await bridge!.listAccounts());
    });
  }

  /** An account's colour was chosen (D50): a local preference, stored and read back; the other windows hear of it. */
  async function setColour(id: number, colour: number) {
    if (!bridge) return;
    await act(async () => {
      await bridge!.setAccountColour(id, colour);
      setAccounts(await bridge!.listAccounts());
    });
  }

  // ---- dragging an account header in the folder pane (D50) ---------------------
  let draggingAccount = $state<number | null>(null);
  /** Where the dragged header would land: before this account, or null for after the last own account. */
  let dropAccountBefore = $state<number | null | undefined>(undefined);

  /** The account whose folder pane section holds the folder `id`, or null. */
  function ownerOf(id: number): number | null {
    for (const a of accounts) if (foldersOf(a.id).some((m) => m.id === id)) return a.id;
    return null;
  }

  /**
   * The target of a folder drag as `f:<folder id>` or `a:<account id>` (a header), so the
   * open account's folders take a move and another own account's take a copy (card ux-61).
   */
  function folderDragAt(doc: Document, x: number, y: number): string | null {
    const id = folderAt(doc, x, y);
    if (id !== null) return `f:${id}`;
    const head = doc.elementFromPoint(x, y)?.closest<HTMLElement>("#pane-folders [data-account]");
    return head ? `a:${head.dataset.account}` : null;
  }

  /** Whether a drop on `target` (from `folderDragAt`) copies the dragged folder to another account. */
  function copyDrop(target: string): { account: number; parent: number | null } | null {
    if (!account || !bridge?.copyFolders) return null;
    // "On this computer" itself holds no mail and is never copied (card ux-41).
    if (draggingFolder?.local && draggingFolder.parentId === null) return null;
    const id = Number(target.slice(2));
    if (target.startsWith("a:")) return acceptsCopy(accounts, account.id, id, null) ? { account: id, parent: null } : null;
    const owner = ownerOf(id);
    if (owner === null || owner === account.id) return null;
    const box = foldersOf(owner).find((m) => m.id === id) ?? null;
    return box && acceptsCopy(accounts, account.id, owner, box) ? { account: owner, parent: id } : null;
  }

  /**
   * A press on a folder of the open account: a drag onto another of its folders or its header
   * moves an editable folder (`lib/rowDrag.ts`, card ux-30); onto another own account's folder or
   * header it opens Copy to account with that target (card ux-61, D66), never a move.
   */
  function folderPress(m: Mailbox, e: PointerEvent) {
    if (!startsRowDrag(e)) return;
    const movable = canEditFolder(m);
    trackRowDrag<string>(e, {
      label: () => m.name,
      at: folderDragAt,
      begin: () => (draggingFolder = m),
      over: (t) => {
        dropTarget = null;
        dropCopyAccount = null;
        dwellOver(t !== null && t.startsWith("f:") ? Number(t.slice(2)) : null);
        if (t === null) return;
        const copy = copyDrop(t);
        if (copy) {
          if (copy.parent === null) dropCopyAccount = copy.account;
          else dropTarget = copy.parent;
          return;
        }
        if (!movable) return;
        if (t === `a:${account?.id}`) dropTarget = canDropFolder(mailboxes, m, null) ? -1 : null;
        else if (t.startsWith("f:") && accepts(Number(t.slice(2)))) dropTarget = Number(t.slice(2));
      },
      drop: (t) => {
        if (t === null) return;
        const copy = copyDrop(t);
        if (copy && account) {
          openCopy(m, account.id, copy.account, copy.parent);
          return;
        }
        if (!movable) return;
        if (t === `a:${account?.id}`) {
          const moved = draggingFolder;
          if (moved && canDropFolder(mailboxes, moved, null)) void moveFolder(moved, null);
        } else if (t.startsWith("f:")) dropOn(Number(t.slice(2)));
      },
      end: () => {
        dwellOver(null);
        draggingFolder = null;
        dropTarget = null;
        dropCopyAccount = null;
      },
    });
  }

  /** A press on an account header: a reorder follows if the pointer moves (`lib/rowDrag.ts`). */
  function accountPress(e: PointerEvent, a: Account) {
    if (isLinked(a) || !startsRowDrag(e)) return;
    const ids = ownAccounts(accounts).map((x) => x.id);
    if (ids.length < 2) return;
    trackRowDrag<ReorderTarget>(e, {
      label: () => a.name,
      at: (doc, x, y) => reorderAt(doc, "panes", ids, x, y),
      begin: () => (draggingAccount = a.id),
      over: (t) => (dropAccountBefore = t === null ? undefined : t.before),
      drop: (t) => {
        if (t === null) return;
        const next = reordered(ids, a.id, t.before);
        if (next.some((id, i) => id !== ids[i])) void reorderAccounts(next);
      },
      end: () => {
        draggingAccount = null;
        dropAccountBefore = undefined;
      },
    });
  }

  /**
   * Marks everything Unread Mail of the account lists as read, after asking (card ux-28, D87): every
   * folder outside Junk Email, Deleted Items, Sent Items and Drafts with unread mail, each through the queue.
   */
  function askMarkUnreadMailRead(a: Account) {
    const n = unifiedCounts(unreadFolders, [a.id]).unread;
    ask = {
      title: "Mark all as read",
      text: n === 0 ? `There is no unread mail in ${a.name}.` : `Mark ${n === 1 ? "the unread message" : `all ${n} unread messages`} in Unread Mail of ${a.name} as read?`,
      action: "Mark as read",
      run: async () => {
        for (const m of foldersOf(a.id)) {
          if (NOT_UNREAD_ROLES.has(m.role ?? "")) continue;
          if ((m.unread ?? 0) > 0) await bridge!.markMailboxRead(m.id);
          releaseFolder(heldRows, m.id);
        }
        if (view === "unread" && viewAccounts.includes(a.id)) await refresh();
        await loadFolderSets(a.id);
      },
    };
  }

  /** Marks the account's Inbox read after asking; the change goes through the queue. */
  function askMarkAccountRead(a: Account) {
    const n = unreadByAccount[a.id] ?? 0;
    ask = {
      title: "Mark all as read",
      text: `Mark ${n === 1 ? "the unread message" : `all ${n} unread messages`} in the Inbox of ${a.name} as read?`,
      action: "Mark as read",
      run: async () => {
        const boxes = await bridge!.listMailboxes(a.id);
        const inbox = boxes.find((m) => m.role === "inbox");
        if (inbox) {
          await bridge!.markMailboxRead(inbox.id);
          releaseFolder(heldRows, inbox.id);
        }
        if (account?.id === a.id || listAcross) await refresh();
        await loadFolderSets(a.id);
      },
    };
  }
  /**
   * The progress row at the end of the list (D49): with a background
   * download while the folder is incomplete; on the web, while a page of
   * the open folder is on its way.
   */
  const progressRow = $derived(
    searched === null &&
      currentMailbox !== null &&
      showsProgress(currentMailbox) &&
      (!bridge?.backfillOnScroll || loadingOlder),
  );
  const hasMore = $derived(
    (view !== null && searched === null && emails.length > 0 && exhaustedAt !== emails.length && moreRows) ||
    searched === null &&
      currentMailbox !== null &&
      emails.length > 0 &&
      exhaustedAt !== emails.length &&
      (!folderComplete(currentMailbox) || moreRows),
  );

  /** Widths of the folder pane and the message list, as the user chose them; see lib/panes.ts. */
  let paneWidths = $state(loadWidths(() => localStorage));
  let shellWidth = $state(0);
  /** The widths shown: the chosen widths fitted to the window. Until the shell is measured, as chosen. */
  const shownWidths = $derived(shellWidth > 0 ? fitWidths(paneWidths, shellWidth) : paneWidths);
  /** Window breakpoints and the reading-pane position; see lib/mailview.ts. */
  const mode = $derived(viewMode(shellWidth, prefs.readingPane));
  const multi = $derived(isMulti(selection));
  /** The list's header counts a dragged range while it is made (card ux-109). */
  const listMulti = $derived(dragIds !== null ? dragIds.length >= 2 : multi);
  const showReader = $derived(!mode.single || composing !== null || (viewing && selected !== null));
  // ---- the My Day pane (card ux-118) -------------------------------------------

  /** The user's choice: My Day is on (off by default). */
  let myDayOn = $state(readFlag(() => localStorage, MYDAY_KEY, false));
  /** Shown over the content in a narrow window while the choice is on; closing it there keeps the choice. */
  let myDayOverlayOpen = $state(readFlag(() => localStorage, MYDAY_KEY, false));
  const myDayInputs = $derived({
    shell: shellWidth,
    folders: shownWidths.folders,
    list: shownWidths.list,
    flyout: mode.flyout,
    single: mode.single,
    reader: prefs.readingPane,
  });
  const myDayWhere = $derived(myDayPlace(myDayInputs));
  const myDayDocked = $derived(module === "mail" && myDayOn && myDayWhere === "dock");
  const myDayOverlay = $derived(module === "mail" && myDayOn && myDayWhere === "overlay" && myDayOverlayOpen);
  /** The list as shown: narrower while My Day is docked beside a reading pane on the right. */
  const listShown = $derived(myDayDocked && mode.reader === "right" ? dockedListWidth(myDayInputs) : shownWidths.list);

  /** The My Day button, Shift+Cmd+Y, View > My Day, and the pin of the button's peek. */
  function toggleMyDay() {
    // A peek from the button shows while My Day is hidden: the click turns it on, as the pin (card ux-128).
    if (peek?.from === "button") closePeek(false);
    if (myDayWhere === "dock") {
      myDayOn = !myDayOn;
      myDayOverlayOpen = false;
    } else if (myDayOn && myDayOverlayOpen) {
      myDayOverlayOpen = false;
    } else {
      myDayOn = true;
      myDayOverlayOpen = true;
      // The folder flyout and My Day are never open together.
      foldersOpen = false;
    }
    writeFlag(() => localStorage, MYDAY_KEY, myDayOn);
  }

  /** The pane's close button: docked, the choice goes off; over the content, only this opening closes. */
  function closeMyDay() {
    if (myDayWhere === "dock") {
      myDayOn = false;
      writeFlag(() => localStorage, MYDAY_KEY, false);
    }
    myDayOverlayOpen = false;
  }

  $effect(() => {
    if (foldersOpen && mode.flyout) myDayOverlayOpen = false;
  });
  $effect(() => {
    // While docked, the overlay follows the choice: a window narrowed with My Day on opens it
    // over the content, and one widened again re-arms it after it was closed there (card ux-121).
    if (myDayWhere === "dock") myDayOverlayOpen = myDayOn;
  });

  /** Opens Calendar on a day (the peek's mini month and last line, My Day's foot line). */
  function showCalendarDay(day: Date) {
    closePeek(false);
    myDayOverlayOpen = false;
    module = "calendar";
    dayToShow = { day: day.getTime(), at: Date.now() };
  }

  /** Opens Calendar on an event, with its popover. */
  function showCalendarEvent(o: { eventId: number; recurrenceId: string | null }) {
    closePeek(false);
    myDayOverlayOpen = false;
    module = "calendar";
    eventToShow = { eventId: o.eventId, recurrenceId: o.recurrenceId, at: Date.now() };
  }

  // ---- the peeks: My Day shown from the rail's Calendar button or the My Day button (cards ux-118, ux-128) ----

  /** The peek showing: where from, opened by a key, held by a press inside. One at a time. */
  let peek = $state<{ from: PeekFrom; keyboard: boolean; held: boolean } | null>(null);
  let workWidth = $state(0);
  const railCalendar = () => document.querySelector<HTMLElement>('.rail [data-rail="calendar"]');
  const myDayCommand = () => document.querySelector<HTMLElement>('[data-command="myDay"]');
  const peekButton = (from: PeekFrom) => (from === "rail" ? railCalendar() : myDayCommand());
  const mayPeek = (from: PeekFrom) =>
    peekAllowed({ from, module, calendar: bridge?.calendar.available ?? false, shown: myDayDocked || myDayOverlay, flyoutOpen: mode.flyout && foldersOpen });
  function hoverFor(from: PeekFrom) {
    const hover: HoverIntent = new HoverIntent(
      () => {
        if (mayPeek(from) && !peek?.held) peek = { from, keyboard: false, held: false };
        else hover.closed();
      },
      () => {
        if (peek?.from === from && !peek.held) peek = null;
      },
    );
    return hover;
  }
  const railHover = hoverFor("rail");
  const buttonHover = hoverFor("button");
  const hoverOf = (from: PeekFrom) => (from === "rail" ? railHover : buttonHover);
  onDestroy(() => {
    railHover.dispose();
    buttonHover.dispose();
  });

  /** The pointer came onto or left a peek's button or the peek; a held peek ignores it, and a shown My Day hides nothing. */
  function peekEnter(from: PeekFrom) {
    if (peek?.held || (peek && peek.from !== from) || !mayPeek(from)) return;
    hoverOf(from).enter();
  }
  function peekLeave(from: PeekFrom) {
    if (peek?.held) return;
    hoverOf(from).leave();
  }

  $effect(() => {
    // Leaving Mail, entering Calendar, showing My Day or opening the folder flyout takes away a peek that may no longer show.
    void [module, myDayDocked, myDayOverlay, foldersOpen, mode.flyout];
    untrack(() => {
      if (peek && !mayPeek(peek.from)) closePeek(false);
    });
  });

  /** Right-click, Shift+F10 or the Menu key on the button: the peek at once, with the focus in it. */
  function openPeek(from: PeekFrom) {
    if (!mayPeek(from)) return;
    // Open as if by hover: unless held, it closes once the pointer has left the button and the peek.
    (from === "rail" ? buttonHover : railHover).closed();
    hoverOf(from).opened();
    peek = { from, keyboard: true, held: false };
  }

  /** A press in a message's frame never reaches the window, but takes the focus from it: that is a click outside the peek too. */
  function frameFocus() {
    if (peek && document.activeElement instanceof HTMLIFrameElement && !document.activeElement.closest("[data-peek]")) closePeek(false);
  }

  function holdPeek() {
    if (!peek || peek.held) return;
    railHover.closed();
    buttonHover.closed();
    peek = { ...peek, held: true };
  }

  function closePeek(refocus: boolean) {
    railHover.closed();
    buttonHover.closed();
    if (peek === null) return;
    const from = peek.from;
    peek = null;
    if (refocus) peekButton(from)?.focus();
  }

  /** The pin of the My Day button's peek: as a click on the button, and the focus goes back to it. */
  function pinMyDay() {
    toggleMyDay();
    myDayCommand()?.focus();
  }

  /** A press outside the peek or an overlaid My Day closes it; the press still does its own work. */
  function pressOutside(e: PointerEvent) {
    const t = e.target instanceof Element ? e.target : null;
    if (peek && !t?.closest("[data-peek]") && !t?.closest(".popover") && !t?.closest(peek.from === "rail" ? '.rail [data-rail="calendar"]' : '[data-command="myDay"]')) closePeek(false);
    if (myDayOverlay && !t?.closest(".myday") && !t?.closest(".popover") && !t?.closest(".scrim") && !t?.closest('[data-command="myDay"]')) myDayOverlayOpen = false;
  }

  const shellColumns = $derived.by(() => {
    const folders = mode.flyout ? "" : `${shownWidths.folders}px `;
    const dock = myDayDocked ? ` ${MYDAY_WIDTH}px` : "";
    if (mode.single || mode.reader === "bottom") return `${folders}minmax(0, 1fr)${dock}`;
    const list = mode.flyout ? listWidthWithoutFolders(paneWidths, shellWidth) : listShown;
    return `${folders}${list}px minmax(0, 1fr)${dock}`;
  });
  const layout = $derived(mode.single ? "single" : mode.reader);
  const selectedRows = $derived.by(() => {
    const ids = new Set(selection.ids);
    return emails.filter((e) => ids.has(e.id));
  });
  /** The accounts of the selected rows in a unified view. */
  const selectedAccounts = $derived(!listAcross ? [] : accountsOf(multi ? selectedRows : selected ? [selected] : []));
  /** Messages of several accounts are selected: Move to, Reply and the rules of one account are off (D50). */
  const acrossAccounts = $derived(selectedAccounts.length > 1);
  let resizing = $state<{ pane: Pane; startX: number; startWidth: number } | null>(null);

  function setPaneWidth(pane: Pane, width: number) {
    paneWidths = resize(paneWidths, pane, width, shellWidth);
  }

  function resizeStart(e: PointerEvent, pane: Pane) {
    if (e.button !== 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    resizing = { pane, startX: e.clientX, startWidth: shownWidths[pane] };
  }

  function resizeMove(e: PointerEvent) {
    if (!resizing) return;
    setPaneWidth(resizing.pane, resizing.startWidth + e.clientX - resizing.startX);
  }

  function resizeEnd() {
    if (!resizing) return;
    resizing = null;
    saveWidths(() => localStorage, paneWidths);
  }

  function resizeKey(e: KeyboardEvent, pane: Pane) {
    const step = e.shiftKey ? STEP_LARGE : STEP;
    const now = shownWidths[pane];
    let width: number;
    if (e.key === "ArrowLeft") width = now - step;
    else if (e.key === "ArrowRight") width = now + step;
    else if (e.key === "Home") width = PANE_LIMITS[pane].min;
    else if (e.key === "End") width = maxWidth(pane, shownWidths, shellWidth);
    else if (e.key === "Enter") width = defaultWidths()[pane];
    else return;
    e.preventDefault();
    setPaneWidth(pane, width);
    saveWidths(() => localStorage, paneWidths);
  }

  function resizeReset(pane: Pane) {
    setPaneWidth(pane, defaultWidths()[pane]);
    saveWidths(() => localStorage, paneWidths);
  }

  /** Row height of the message list for the density; see "Density" in docs/06-design-system.md. */
  const rowHeight = $derived(prefs.density === "comfortable" ? 76 : 56);

  /** Another window changed something this one shows. */
  async function settingsChanged(topic: SettingsTopic) {
    if (topic === "appearance") {
      const { conversations: before, textLinks } = prefs;
      prefs = refreshAppearance();
      // The core puts the links in, so what is open is rendered again (card ux-140).
      if (prefs.textLinks !== textLinks) void privacyChanged();
      if (prefs.conversations !== before && searched === null) {
        if (view !== null) void selectView(view, false, viewOnly);
        else if (mailboxId !== null) void selectMailbox(mailboxId);
      }
    } else if (topic === "mail") {
      signaturePlacement = loadPlacement();
      prefs = refreshAppearance();
      await loadCategories();
      await refreshOutbox();
    } else if (topic === "accounts") {
      await accountsChanged();
    } else if (topic === "calendar" || topic === "contacts") {
      setWeekStart(loadCalendarPrefs(() => localStorage).weekStart);
      pimPrefsVersion += 1;
    } else if (topic === "privacy") {
      await privacyChanged();
    }
  }

  /**
   * The remote-image policy or the allowed senders changed (Settings, or
   * "Always from this sender"): the open message and conversation are
   * rendered again under the new settings (card ux-45). Also when "Turn
   * addresses into links" changed (card ux-140).
   */
  async function privacyChanged() {
    imagesEpoch += 1;
    const row = selected;
    if (!bridge || !row || !message) return;
    try {
      const loaded = await bridge.loadMessage(row.id);
      if (selected?.id === row.id) message = loaded;
    } catch (e) {
      if (selected?.id === row.id) {
        messageError = errorText(e);
        messageNotDownloaded = false;
      }
    }
  }

  /** An account was added or removed, here or in the Settings window. */
  async function accountsChanged() {
    if (!bridge) return;
    setAccounts(await bridge.listAccounts());
    void loadFolderSets();
    if (account && accounts.some((a) => a.id === account?.id)) {
      // A new password may have been saved in Settings (ux-05): try it at once.
      if (signInFailed) {
        await refreshOutbox();
        void sync();
      }
      return;
    }
    account = null;
    const next = accounts[0];
    if (next) {
      await openAccount(next);
    } else {
      mailboxes = [];
      emails = [];
      selected = null;
      message = null;
    }
  }

  /** Settings in a dialog of this view, where the shell has no Settings window (the web client, card p4-08). */
  let settingsDialog = $state<SettingsPage | null>(null);

  /** Whether "Check server settings…" can open for the account: its own (not shared with the user), in a shell that changes settings (card ux-41). */
  function changesSettings(a: Account): boolean {
    return !a.parentId && !(bridge?.settings.hidden ?? []).includes("account-settings");
  }

  function openSettings(page?: SettingsPage) {
    if (!bridge) return;
    if (!bridge.settings.window) {
      settingsDialog = page ?? settingsDialog ?? "accounts";
      return;
    }
    void act(() => bridge!.openSettings(page));
  }

  /** Rules or Automatic replies of the selected folder's account (D50). */
  function openMailSettings(page: AccountMailPage) {
    openSettings(account ? accountPage(page, account.id) : page);
  }

  /** The read state the open list is about, or null. */
  const listed = () => listedState({ searching: searched !== null, searchUnread: !!filters.unread, unreadView: view === "unread", filter: readFilter });

  /** Notes that the user is changing the read state of a message shown in, or in the conversation of, `row`. */
  function hold(row: EmailRow, id: number, read: boolean) {
    const folder = rowFolder(row);
    noteRead(heldRows, listed(), id, row.mailboxIds ?? (folder === null ? [] : [folder]), read);
  }

  /** The list's order with the messages held in it. */
  function listOrder(): ListSort {
    return heldRows.size > 0 && listed() !== null ? { ...listSort, held: [...heldRows.keys()] } : listSort;
  }

  /** A page of the folder: conversations or messages, as chosen. */
  function folderPage(b: CoreBridge, id: number, offset: number, limit: number) {
    return grouped ? b.listConversations(id, offset, limit, readFilter, listOrder()) : b.listEmails(id, offset, limit, { ...listOrder(), read: readFilter });
  }

  /** A page of a unified view over the included accounts (D50). */
  function viewPage(b: CoreBridge, name: UnifiedName, offset: number, limit: number) {
    // The Unread view of every account is the filter's own, so it is never filtered further;
    // Unread Mail of one account takes the other choices (Flagged, To me, Has attachments).
    const read = name === "unread" && viewOnly === null ? "all" : readFilter;
    return name === "inboxes" && grouped
      ? b.listViewConversations(viewAccounts, offset, limit, read, listOrder())
      : b.listViewEmails(name, viewAccounts, offset, limit, { ...listOrder(), read });
  }

  /** The folders of an account: the open account's live list, the stored one of the others. */
  function accountFolders(id: number | null): Mailbox[] {
    if (id === null) return [];
    return id === account?.id ? mailboxes : (folderSets[id] ?? []);
  }

  /** The account a row belongs to: its own in a unified view, the open account otherwise. */
  function rowAccount(row: EmailRow): number | null {
    return row.accountId ?? account?.id ?? null;
  }

  /** The folder of `role` in the row's account. */
  function roleFolderOf(row: EmailRow, role: string): number | null {
    return accountFolders(rowAccount(row)).find((m) => m.role === role)?.id ?? null;
  }

  /**
   * The folder a row is listed from, which moves and conversation actions
   * act on: the open folder; in All Inboxes the row's account's Inbox; none
   * in search results, Unread and Flagged (a move then leaves every folder).
   */
  function rowFolder(row: EmailRow): number | null {
    if (searched !== null) return null;
    if (view === null) return mailboxId;
    return view === "inboxes" ? roleFolderOf(row, "inbox") : null;
  }

  /** The row's account and colour, for its marks in a unified view. */
  function rowMark(row: EmailRow): { name: string; style: string } | null {
    const a = row.accountId === undefined ? undefined : accounts.find((x) => x.id === row.accountId);
    return a ? { name: a.name, style: accountColourStyle(accounts, a.id) } : null;
  }

  /**
   * In a unified view, makes the row's account the one commands act on
   * (D50) without changing the list: its folders for Move to, its rules,
   * automatic replies and categories.
   */
  function actOn(row: EmailRow) {
    const id = row.accountId;
    if (!listAcross || id === undefined) return;
    actOnAccount(id);
  }

  /** Makes `id` the account commands act on, keeping the list (D50, D68). */
  function actOnAccount(id: number) {
    if (account?.id === id) return;
    const a = accounts.find((x) => x.id === id);
    if (!a) return;
    account = a;
    mailboxes = folderSets[a.id] ?? [];
    autoReplies = null;
    rulesState = null;
    signatureState = { pending: [], error: null };
    syncError = null;
    void loadCategories();
    void loadAutoReplies();
    void loadRules();
  }

  /** Opens a unified view (D50): every included account's mail that the view selects. */
  async function selectView(name: UnifiedName, keepFilter = false, only: number | null = null) {
    if (!bridge) return;
    if (!keepFilter) readFilter = "all";
    heldRows.clear();
    // The unified views cover every account (D53); Unread Mail covers one and keeps the filter.
    if (only === null) railFilter = null;
    clearSearch();
    viewOnly = only;
    view = name;
    mailboxId = null;
    selected = null;
    message = null;
    thread = [];
    confirmDestroy = false;
    exhaustedAt = null;
    moreRows = false;
    selection = { ids: [], anchor: null };
    viewing = false;
    foldersOpen = false;
    listLoading = true;
    emails = [];
    try {
      const rows = await viewPage(bridge, name, 0, PAGE);
      if (view === name) {
        emails = rows;
        moreRows = rows.length === PAGE;
      }
    } catch (e) {
      actionError = errorText(e);
    } finally {
      if (view === name) listLoading = false;
    }
    if (view === name) await openOnArrival();
  }

  /** The version of this build and, where the build can update itself, a check at start-up, every hour and when the window regains focus (card rel-06). */
  async function watchUpdates(b: CoreBridge) {
    try {
      const state = await b.getUpdateState();
      appVersion = state.version;
      if (!state.configured) return;
      stopUpdateProgress = await b.onUpdateProgress((p) => {
        if (updateInstalling !== null) updateInstalling = p;
      });
      updateSchedule = createScheduler({
        check: async () => {
          try {
            const offer = await b.checkForUpdate();
            if (offer?.version !== updateOffer?.version) updateLater = false;
            updateOffer = offer;
            return true;
          } catch {
            // The button stays as it was; Settings › About shows the reason.
            return false;
          }
        },
        now: () => Date.now(),
        setTimer: (fn, ms) => setTimeout(fn, ms),
        clearTimer: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
      });
      await updateSchedule.start();
    } catch {
      // No version to show.
    }
  }

  function updatePercent(p: UpdateProgress | null | "start"): string {
    return p && p !== "start" && p.total ? `Updating · ${Math.min(100, Math.floor((p.downloaded / p.total) * 100))}%` : "Updating…";
  }

  async function installUpdate() {
    if (!bridge || updateInstalling !== null) return;
    updatePop = false;
    updateInstalling = "start";
    try {
      await bridge.installUpdate();
    } catch (e) {
      toast = { text: errorText(e) };
      updateInstalling = null;
    }
  }

  function errorText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  onMount(async () => {
    try {
      const b = await getBridge();
      bridge = b;
      // The server's sign-in page may have sent the browser back with an answer.
      try {
        await b.oauth?.resume();
      } catch (e) {
        signInError = errorText(e);
      }
      setAccounts(await b.listAccounts());
      const first = accounts.find((a) => a.isDefault) ?? accounts[0];
      // Start-up brings every account up to date, as Sync does.
      if (first) await openAccount(first, null, true);
      void announceFirstView();
      void loadFolderSets();
      void loadOfflineMail();
      void watchUpdates(b);
      // The desktop shell announces queue changes (card p2-37): the outbox
      // is read on them, with a slow poll only as a safety net.
      const queueEvents = (await b.onQueueChanged?.(coalesce(refreshOutbox))) ?? undefined;
      stopQueueChanged = queueEvents;
      stopOutboxPoll = visiblePoll(() => void refreshOutbox(), queueEvents ? OUTBOX_FALLBACK_MS : OUTBOX_POLL_MS, document);
      // The desktop shell wakes snoozed mail on its own deadline and tells the window
      // (card perf-09); only a core that runs in the page needs this timer.
      if (b.shellWakesSnoozed !== true)
        snoozePoll = setInterval(async () => {
          try {
            if ((await b.wakeSnoozed()) > 0) await refresh();
          } catch {
            // Tried again at the next tick.
          }
        }, 30_000);
      stopMailChanged = await b.onMailChanged((id) => void mailChanged(id));
      // A page of the background download of message lists (D49).
      stopCoverage = await b.onMailCoverage((e) => void coverageChanged(e));
      // A sync found accounts others share with the user, or lost one.
      stopAccountsChanged = (await b.onAccountsChanged?.(() => void accountsChanged())) ?? undefined;
      // Push synced the contacts alone; the Contacts module lists every account's.
      stopPimChanged = await b.onPimChanged((e) => {
        if (e.contacts) contactsVersion += 1;
        // A queue run may have refused or made a change (card ux-87).
        void loadRefused();
      });
      stopMenuCommand = await b.onMenuCommand((action) => menuCommand(action));
      // A new-mail notification was clicked (card ux-49).
      stopOpenMessage = (await b.onOpenMessage?.((t) => void openNotified(t))) ?? undefined;
      // A command picked in the tray menu (card ux-107).
      stopTrayCommand = (await b.onTrayCommand?.((a) => void trayCommand(a))) ?? undefined;
      stopFileDrop = await b.onFileDrop(fileDropped);
      stopExport = await b.onExportProgress(exportProgress);
      stopSyncError = await b.onSyncError(backgroundSync);
      stopRulesSorted = await b.onRulesSorted(showRulesSorted);
      stopRulesProgress = await b.onRulesProgress((p) => {
        // One line: the run still going wins; a finished one clears only itself.
        if (p.done < p.total) rulesProgress = p;
        else if (rulesProgress?.accountId === p.accountId) rulesProgress = null;
      });
      stopSettingsChanged = await b.onSettingsChanged((topic) => void settingsChanged(topic));
      // A composer window closed: its draft may be in Drafts or the Outbox now.
      stopComposerClosed = await b.onComposerClosed(() => void (async () => {
        await refreshOutbox();
        await refresh();
      })());
      stopReminderOpen = await b.calendar.reminders.onOpenItem((eventId, recurrenceId, emailId) => {
        if (emailId !== undefined) {
          void openFollowUp(emailId);
          return;
        }
        module = "calendar";
        eventToShow = { eventId, recurrenceId, at: Date.now() };
      });
      // An import that did not finish is offered again at start-up, in Settings.
      if ((await b.importJobs()).some((j) => j.state !== "done" && !j.active)) await b.openSettings("import");
    } catch (e) {
      startError = errorText(e);
      void announceFirstView();
    }
  });

  /**
   * Opens what a clicked new-mail notification names (card ux-49): Mail, the
   * account and folder (opening another account clears the rail filter, D53
   * "Clearing"), then the message, selected and in view. A message that left
   * the folder since leaves the folder open with nothing selected.
   */
  async function openNotified(t: OpenTarget) {
    if (!bridge) return;
    const a = accounts.find((x) => x.id === t.accountId);
    if (!a) return;
    module = "mail";
    try {
      if (view !== null || account?.id !== a.id) await openAccount(a, t.mailboxId);
      else if (mailboxId !== t.mailboxId || searched !== null) await selectMailbox(t.mailboxId);
      if (t.emailId === null) return;
      const row = emails.find((e) => e.id === t.emailId);
      if (!row) return;
      selection = { ids: [], anchor: row.id };
      await open(row);
      await tick();
      list?.reveal(row.id);
    } catch (e) {
      actionError = errorText(e);
    }
  }

  /** A command from the tray menu (card ux-107): the handlers of the app's own commands. */
  async function trayCommand(action: TrayCommand) {
    switch (action) {
      case "allInboxes":
        // All Inboxes with the Unread filter: the mail the menu left out.
        module = "mail";
        readFilter = "unread";
        await selectView("inboxes", true);
        return;
      case "newMessage":
        await newMessage();
        return;
      case "newEvent":
        module = "calendar";
        newEventRequest = { meeting: false };
        return;
      case "sync":
        await syncNow();
        return;
      case "reportProblem":
        openReportProblem();
    }
  }

  /** The system writes times on a 12-hour clock: the tray's meeting times follow it. */
  const hour12 = new Intl.DateTimeFormat(undefined, { hour: "numeric" }).resolvedOptions().hour12 === true;
  $effect(() => {
    const off = offline;
    if (!bridge) return;
    void bridge.setTrayStatus?.(off, hour12).catch(() => {});
  });

  /** Shows the message of a follow-up reminder (card p4-23). */
  async function openFollowUp(emailId: number) {
    if (!bridge) return;
    try {
      const row = emails.find((e) => e.id === emailId) ?? (await bridge.listConversation(emailId)).find((r) => r.id === emailId);
      if (!row) return;
      module = "mail";
      await open(row);
    } catch (e) {
      actionError = errorText(e);
    }
  }

  function connectivity() {
    offline = !navigator.onLine;
    if (!offline) void sync();
  }

  onDestroy(() => {
    stopFileDrop?.();
    stopExport?.();
    stopMailChanged?.();
    stopCoverage?.();
    stopAccountsChanged?.();
    stopPimChanged?.();
    stopMenuCommand?.();
    stopSyncError?.();
    stopRulesSorted?.();
    stopRulesProgress?.();
    clearTimeout(rulesSortedTimer);
    stopUpdateProgress?.();
    updateSchedule?.stop();
    stopSettingsChanged?.();
    stopComposerClosed?.();
    stopReminderOpen?.();
    stopOpenMessage?.();
    stopTrayCommand?.();
    clearTimeout(stepTimer);
    stopOutboxPoll?.();
    stopQueueChanged?.();
    clearInterval(snoozePoll);
    clearTimeout(searchTimer);
  });

  /** Reads the outbox and refused changes; when something left the outbox
   * or a change was refused, the server changed, so the lists are read
   * again (the queue syncs after each successful write). */
  async function refreshOutbox() {
    void loadRefused();
    if (!bridge || !account) return;
    const b = bridge;
    try {
      const listed = [...accounts];
      const next = mergeByAccount(await Promise.all(listed.map(async (a) => [a.id, await b.listOutbox(a.id)] as const)));
      const left = outbox.some((o) => !next.some((n) => n.draftId === o.draftId));
      noticeScheduled(next);
      outbox = keepIfSame(outbox, next);
      // The report left the Outbox: the queue sent it (card ux-127).
      if (pendingReport !== null && !next.some((n) => n.draftId === pendingReport)) {
        pendingReport = null;
        toast = { text: sentText(false), icon: "check", seconds: 6 };
      } else if (pendingReport !== null && next.some((n) => n.draftId === pendingReport && n.failed)) {
        // Not sent: the Outbox shows it with Retry, as any message.
        pendingReport = null;
      }
      // A scheduled send taken back for editing is a draft again once the server confirmed.
      for (const id of [...editWhenBack]) {
        if (next.some((n) => n.draftId === id)) continue;
        editWhenBack.delete(id);
        openDraft(id);
      }
      await loadQuotas();
      const failed = mergeByAccount(await Promise.all(listed.map(async (a) => [a.id, await b.listFailedChanges(a.id)] as const)));
      const refused = failed.some((f) => !failedChanges.some((o) => o.operationId === f.operationId));
      failedChanges = keepIfSame(failedChanges, failed);
      const replies = await bridge.getAutoReplies(account.id);
      // A sync or a send that finished may have changed what the server holds.
      if (autoReplies?.pending && !replies.pending) await refresh();
      autoReplies = keepIfSame(autoReplies, replies);
      const signatures = await bridge.getSignatureState(account.id);
      // A saved or refused signature changes what the server holds.
      const signaturesSettled = signatureState.pending.length > 0 && signatures.pending.length === 0;
      signatureState = keepIfSame(signatureState, signatures);
      if (signaturesSettled) fromGroups = await loadFromGroups(bridge, composing?.accountId ?? account.id);
      const nextRules = await bridge.getRules(account.id);
      if (rulesState?.pending && !nextRules.pending) await refresh();
      rulesState = keepIfSame(rulesState, nextRules);
      if (left || refused) {
        await refresh();
        await loadFolderSets();
      }
    } catch {
      // The next poll tries again; store errors show on the next action.
    }
  }

  /** The shell synced an account by itself (push or the periodic fallback). */
  async function mailChanged(id: number) {
    syncedAt.set(id, Date.now());
    calendarVersion++;
    // A sync may have stored a new quota; the outbox poll no longer reads it every few seconds (card p2-37).
    void loadQuotas().catch(() => undefined);
    // The web client learns of shared accounts from the account list after
    // a sync (cards p4-16, p4-17).
    if (bridge && !bridge.onAccountsChanged) {
      const list = await bridge.listAccounts().catch(() => accounts);
      if (list.length !== everyAccount.length) setAccounts(list);
    }
    void loadFolderSets(id);
    if (account?.id !== id) {
      // A unified view shows every included account's mail (D50).
      if (listAcross && (searched !== null ? searchTargets.some((t) => t.accountId === id) : viewAccounts.includes(id))) {
        await refresh().catch(() => undefined);
      }
      return;
    }
    try {
      contactsVersion += 1;
      await refresh();
      await loadAutoReplies();
      await loadRules();
      lastSync = new Date();
    } catch {
      // Store errors show on the next action.
    }
  }

  async function act(work: () => Promise<void>) {
    actionError = null;
    try {
      await work();
    } catch (e) {
      actionError = errorText(e);
    }
  }

  async function compose(make: () => Promise<Draft>, from: Account | null = account, knownDraft: number | null = null, openWith?: ComposerOpen) {
    if (!bridge || !from) return;
    const b = bridge;
    const a = from;
    if (!b.hasComposerWindow) {
      const open = knownDraft !== null && dock.panels.some((p) => p.draftId === knownDraft);
      if (open) {
        dock = dockState.restore(dock, knownDraft, windowWidth);
        return;
      }
      if (dock.panels.length >= dockState.MAX_PANELS) {
        actionError = dockState.TOO_MANY;
        return;
      }
    }
    await act(async () => {
      const made = await make();
      // A draft of another account (from the Outbox, which lists every account) offers its own identities.
      const ids = await loadFromGroups(b, made.accountId ?? a.id);
      if (b.hasComposerWindow) {
        fromGroups = ids;
        composing = made;
        return;
      }
      const result = dockState.open(dock, { draftId: made.id, accountId: made.accountId, subject: made.subject }, windowWidth);
      if (result.refused !== null) throw new Error(result.refused);
      docked[made.id] = { draft: made, from: ids, ...(openWith ? { openWith } : {}) };
      dock = result.dock;
    });
  }

  /** A floating panel is done: forget its draft; Drafts and the Outbox may have changed. */
  async function panelFinished(draftId: number) {
    dock = dockState.close(dock, draftId);
    delete docked[draftId];
    await refreshOutbox();
  }

  /**
   * Makes a draft and opens it in a composer window of its own (card p2-21);
   * the shell without windows (the web client) composes inline instead.
   */
  async function composeInWindow(make: () => Promise<Draft>, from: Account | null = account, openWith?: ComposerOpen) {
    if (!bridge || !from) return;
    const b = bridge;
    if (!b.hasComposerWindow) return compose(make, from, null, openWith);
    await act(async () => {
      const made = await make();
      // `make` may prefill fields (To); the window reads the saved draft.
      await b.saveDraft(made.id, {
        identityId: made.identityId,
        to: made.to,
        cc: made.cc,
        bcc: made.bcc,
        subject: made.subject,
        bodyHtml: made.bodyHtml,
      });
      await b.openComposer(made.id, openWith);
    });
  }

  /** Moves the inline reply to a window of its own; the composer saved it first. */
  /** `id` is the composer's own: a change of From may have moved the draft (ux-10). */
  async function popOut(id: number) {
    if (!bridge || !composing) return;
    composing = null;
    await act(async () => {
      await bridge!.openComposer(id);
    });
  }

  /** `template`: Message from template… (card ux-120), the composer opens with its Insert template picker. */
  async function newMessage(template = false) {
    // New messages come from the default account (Settings, Accounts). Like
    // writing to a contact, this opens that account so the composer and the
    // lists agree.
    const from = accounts.find((a) => a.isDefault) ?? account;
    if (!bridge || !from) return;
    // A unified view stays: the message starts on the default account (D50).
    if (view === null && account?.id !== from.id) await openAccount(from);
    void composeInWindow(() => bridge!.createDraft(from.id), from, template ? "template" : undefined);
  }

  // ---- the New menu of the command bar (card ux-120) ----------------------------

  /** What the New menu can create; read from the local store after syncs and again when the menu opens. */
  let newCan = $state<NewAvailability>({ mail: true, calendar: true, book: true });

  async function readNewCan(): Promise<NewAvailability> {
    const b = bridge;
    const mail = accounts.length > 0;
    if (!b) return { mail, calendar: false, book: false };
    const anyOf = async (list: Account[], test: (a: Account) => Promise<boolean>) =>
      (await Promise.all(list.map((a) => test(a).catch(() => false)))).some((x) => x);
    const [calendar, book] = await Promise.all([
      b.calendar.available
        ? anyOf(
            everyAccount.filter((a) => a.calendar !== false),
            async (a) => (await b.calendar.listCalendars(a.id)).some((c) => c.mayWrite),
          )
        : Promise.resolve(false),
      // The accounts Contacts lists.
      anyOf(
        everyAccount.filter((a) => a.contacts !== false && (a.mail !== false || a.dav)),
        async (a) => (await b.listAddressBooks(a.id)).some((x) => x.mayWrite),
      ),
    ]);
    return { mail, calendar, book };
  }

  $effect(() => {
    void [everyAccount, accounts, contactsVersion, calendarVersion];
    let live = true;
    void readNewCan().then((c) => {
      if (live) newCan = c;
    });
    return () => {
      live = false;
    };
  });

  /** Runs an item of the New menu, or ⌘N (Ctrl+N) in Contacts; each goes through the module's existing entry point. */
  function newItem(kind: NewKind) {
    switch (kind) {
      case "message":
        void newMessage();
        return;
      case "template":
        void newMessage(true);
        return;
      case "event":
      case "meeting":
        module = "calendar";
        newEventRequest = { meeting: kind === "meeting" };
        return;
      case "contact":
        module = "contacts";
        contactsTarget = { kind: "new" };
        return;
      case "contactGroup":
        module = "contacts";
        contactsTarget = { kind: "newGroup" };
    }
  }

  /** The split arrow's menu for a module; `own` adds what only the module knows (Contacts: the open book takes a group). */
  function newMenuFor(m: NewModule, own: Partial<NewAvailability> = {}): SplitMenu {
    return {
      label: "New items",
      disabled: !newMenuUsable(m, { ...newCan, ...own }),
      items: async () => {
        newCan = await readNewCan();
        return newMenuItems(m, { ...newCan, ...own }, hint("new"), newItem);
      },
    };
  }

  /** A new message to these addresses, from the Contacts module or a sender card. */
  async function composeTo(accountId: number, to: string) {
    if (!bridge) return;
    const b = bridge;
    const target = accounts.find((a) => a.id === accountId);
    if (target && account?.id !== accountId) await openAccount(target);
    module = "mail";
    void composeInWindow(async () => ({ ...(await b.createDraft(accountId)), to }));
  }

  /**
   * An email address clicked in a message (card ux-141): a new message from
   * the account of that message, or from the default account for an opened
   * file. The mail shown stays. Without an account the system's mail program
   * takes the address.
   */
  async function writeToAddress(address: string) {
    const b = bridge;
    if (!b) return;
    const from = accounts.find((a) => a.isDefault) ?? accounts[0];
    if (!from) return act(() => b.openMailAddress(address));
    const clicked = shownMessage();
    // No message was ever shown, so none was clicked: no account to guess.
    if (clicked === null) return;
    const emailId = clicked === "file" ? null : clicked;
    // A composer in the page would open below the viewer of the file.
    if (!b.hasComposerWindow) eml = null;
    await composeInWindow(() => b.createAddressDraft(address, emailId, emailId === null ? from.id : null), from, "address");
  }

  function showContact(accountId: number, contactId: number) {
    contactsTarget = { kind: "open", accountId, contactId };
    module = "contacts";
  }

  /** A message of a contact's "Recent mail": opened in Mail, in the account it belongs to. */
  async function showMailFromContact(accountId: number, row: EmailRow) {
    if (!bridge) return;
    const target = accounts.find((a) => a.id === accountId);
    if (target && account?.id !== accountId) await openAccount(target);
    module = "mail";
    await open(row);
  }

  function addContact(accountId: number, name: string | null, email: string) {
    contactsTarget = { kind: "add", accountId, name, email };
    module = "contacts";
  }

  function reply(mode: ReplyMode, row: EmailRow | null = selected) {
    if (bridge && row) void compose(() => bridge!.createReply(row.id, mode));
  }

  function openDraft(draftId: number) {
    if (!bridge) return;
    const b = bridge;
    void compose(async () => {
      const draft = await b.loadDraft(draftId);
      if (draft.sending) throw new Error("This message is queued for sending; see the Outbox.");
      return draft;
    }, account, draftId);
  }

  /** Scheduled sends already announced, so each is announced once; the first read only fills it. */
  const announced = new Set<number>();
  let outboxRead = false;
  /** Scheduled sends being taken back to edit: opened when the server has confirmed. */
  const editWhenBack = new Set<number>();
  /** The mailbox quota of each account the server reports one for (cards p4-15 and ux-71). */
  /** The folder or view the message list shows, as its heading says it. */
  const listTitle = $derived(
    searched !== null ? "Search results" : view !== null ? (viewOnly !== null ? UNREAD_MAIL.name : viewLabel(view)) : (currentMailbox?.name ?? ""),
  );

  let quotas = $state<Record<number, Quota>>({});
  /** Whether each account's folder pane section shows its mailbox space line (card ux-71); on unless turned off. */
  let quotaLineOn = $state<Record<number, boolean>>({});

  /** Reads the stored quota and the line's choice of every account; the quota is stored by each sync. */
  async function loadQuotas() {
    const b = bridge;
    if (!b) return;
    const read: Record<number, Quota> = {};
    for (const a of [...accounts]) {
      const q = await b.accountQuota(a.id).catch(() => null);
      // A server that sets no limit shows no line, like one that reports none (card p5-11).
      if (q && isLimited(q)) read[a.id] = q;
    }
    quotas = keepIfSame(quotas, read);
    quotaLineOn = keepIfSame(quotaLineOn, Object.fromEntries(accounts.map((a) => [a.id, loadQuotaLine(() => localStorage, a.id)])));
  }

  function setQuotaLine(id: number, on: boolean) {
    quotaLineOn[id] = on;
    saveQuotaLine(() => localStorage, id, on);
    void bridge?.settingsChanged("mail");
  }

  /** Says what happened to a message just sent with a delay or a time: "Message sent. Undo", or when it will go. */
  function noticeScheduled(next: OutboxItem[]) {
    const now = Date.now();
    for (const item of next) {
      if (!isScheduled(item, now) || item.sendAt == null || announced.has(item.draftId)) continue;
      announced.add(item.draftId);
      if (!outboxRead) continue;
      const ahead = item.sendAt - Math.floor(now / 1000);
      const text = ahead <= 60 ? "Message sent." : `Scheduled for ${describeWhen(item.sendAt)}.`;
      toast = { text, undo: () => void unschedule(item.draftId, true), seconds: ahead <= 60 ? Math.max(ahead, 3) : undefined };
    }
    outboxRead = true;
  }

  /** Takes a scheduled send back (Undo, Edit, Cancel send): the server may need a moment, so Edit opens the draft when it is back. */
  async function unschedule(draftId: number, edit: boolean) {
    if (!bridge) return;
    const b = bridge;
    toast = null;
    await act(async () => {
      const result = await b.unscheduleDraft(draftId);
      if (result === "editable") {
        if (edit) openDraft(draftId);
        else toast = { text: "Sending cancelled. The message is in Drafts." };
      } else if (edit) {
        editWhenBack.add(draftId);
      } else {
        toast = { text: "Cancelling the scheduled send. The message will be in Drafts." };
      }
      await refreshOutbox();
    });
  }

  /** Takes a waiting message back out of the queue and keeps it as a draft. */
  async function cancelSend(draftId: number) {
    if (!bridge) return;
    const b = bridge;
    await act(async () => {
      await b.reopenDraft(draftId);
      const d = await b.loadDraft(draftId);
      await b.saveDraft(draftId, { identityId: d.identityId, to: d.to, cc: d.cc, bcc: d.bcc, subject: d.subject, bodyHtml: d.bodyHtml });
      await refreshOutbox();
      toast = { text: "Sending cancelled. The message is in Drafts." };
    });
  }

  // A narrower window can hold fewer expanded panels.
  $effect(() => {
    const width = windowWidth;
    untrack(() => (dock = dockState.resized(dock, width)));
  });

  async function composerClosed() {
    composing = null;
    await refreshOutbox();
  }

  /**
   * Makes an account the one the window acts on (D50: the selected folder's
   * account), at `folder` or its Inbox. Shows what the store holds at once,
   * then syncs that account alone in the background when it is not current
   * (card p2-34), or every account with `syncAll`. The Outbox and refused
   * changes list every account, so they stay.
   */
  async function openAccount(a: Account, folder: number | null = null, syncAll = false) {
    account = a;
    view = null;
    mailboxId = folder;
    mailboxes = folderSets[a.id] ?? [];
    emails = [];
    listLoading = true;
    selected = null;
    message = null;
    composing = null;
    autoReplies = null;
    signatureState = { pending: [], error: null };
    rulesState = null;
    syncError = null;
    actionError = null;
    selection = { ids: [], anchor: null };
    viewing = false;
    foldersOpen = false;
    clearSearch();
    await refresh();
    // The folders and the list are drawn: the window can be shown before a
    // message opens, which may need the server.
    void announceFirstView();
    await openOnArrival();
    void loadCategories();
    // The outbox and refused changes show at once, not on the first poll (ux-03).
    void refreshOutbox();
    void loadAutoReplies();
    void loadRules();
    if (syncAll) void sync();
    else void syncOpened(a);
  }

  let firstViewAnnounced = false;

  /**
   * Tells the shell, once, that the window's first view is drawn, so the
   * main window, built hidden, is shown with the UI already painted.
   */
  async function announceFirstView() {
    if (firstViewAnnounced) return;
    firstViewAnnounced = true;
    await tick();
    // The real UI has a first view (also the onboarding page or an error):
    // the launch splash of index.html fades out (card ux-106).
    removeSplashNow();
    const dark = document.documentElement.dataset.theme === "dark";
    try {
      await (bridge ?? (await getBridge())).windowReady(dark);
    } catch {
      // Without a shell the window is shown after the shell's own timeout.
    }
  }

  /**
   * Syncs the account just opened when its copy may be out of date (card
   * p2-34): the shell says so (no push stream open and no sync within a
   * minute); a shell that cannot say is answered from this window's own
   * record. A shared account is synced through its owner's.
   */
  async function syncOpened(a: Account) {
    if (!bridge || offline) return;
    // A sync already running may not cover this account: ask again after it.
    if (syncing) {
      openedWhileSyncing = a;
      return;
    }
    const target = (a.parentId != null ? accounts.find((x) => x.id === a.parentId) : a) ?? a;
    const due = bridge.syncDue
      ? await bridge.syncDue(target.id).catch(() => true)
      : Date.now() - (syncedAt.get(target.id) ?? -Infinity) >= OPEN_SYNC_FRESH_MS;
    if (due && account?.id === a.id) await sync([target]);
  }

  /**
   * The search results shown that only a server found, as the store holds
   * them now, without those it no longer has or a change is taking out
   * (card ux-130): reading the results again must not shorten the list.
   */
  async function foundByServer(b: CoreBridge, listed: Set<number>): Promise<EmailRow[]> {
    const rows = emails.filter((e) => serverFound.has(e.id) && !listed.has(e.id) && !leaving.has(e.id));
    const now = await Promise.all(
      rows.map(async (row) => {
        const found = (await b.listConversation(row.id)).find((e) => e.id === row.id);
        return found && (row.accountId === undefined ? found : { ...found, accountId: row.accountId });
      }),
    );
    return now.filter((e) => e !== undefined).filter((e) => !filters.unread || e.unread || heldRows.has(e.id));
  }

  /** Changes being stored (card ux-129): until the last one is done, the list is read by it alone. */
  let changing = 0;
  /** Something asked for a refresh meanwhile. */
  let refreshOwed = false;
  /** Rows a change is taking out of the list; the open one stays in the reading pane until the next opens. */
  const leaving = new Set<number>();
  /** The refresh started last. An earlier one still waiting for its answers leaves the state to it. */
  let refreshing: { done: Promise<void> } | null = null;

  /**
   * Reads the folders and the shown list again from the store, keeping as
   * many rows as are shown. While a change runs, its own refresh shows
   * everything at its end, so rows it removes leave together (card ux-129).
   */
  async function refresh() {
    if (changing > 0) refreshOwed = true;
    else await refreshNow();
  }

  async function refreshNow() {
    const run = { done: Promise.resolve() };
    refreshing = run;
    run.done = readList(() => refreshing === run);
    await run.done;
    // An older refresh ends when the newer one has shown its list.
    while (refreshing !== null && refreshing !== run) {
      const newer: { done: Promise<void> } = refreshing;
      await newer.done;
      if (refreshing === newer) break;
    }
  }

  async function readList(latest: () => boolean) {
    if (!bridge || !account) return;
    exhaustedAt = null;
    const id = account.id;
    const boxes = await bridge.listMailboxes(id);
    if (!latest()) return;
    folderSets = { ...folderSets, [id]: boxes };
    // Opening a row of another account made that one current meanwhile; its
    // folders are shown already.
    if (account?.id === id) mailboxes = boxes;
    // A row of another account in a search across accounts made its account
    // current; the folder the search started from stays (D68).
    const away = searched !== null && searchHome !== null && searchHome !== id;
    if (view === null && !away && (mailboxId === null || !mailboxes.some((m) => m.id === mailboxId))) {
      mailboxId = (mailboxes.find((m) => m.role === "inbox") ?? mailboxes[0])?.id ?? null;
    }
    const b = bridge;
    const [text, name, box] = [searched, view, mailboxId];
    const shown = [searched, view, viewOnly, mailboxId, listSort, readFilter];
    // Another folder, view or search opened meanwhile reads its own list.
    const current = () => latest() && [searched, view, viewOnly, mailboxId, listSort, readFilter].every((now, i) => now === shown[i]);
    if (text !== null) {
      // Another scope or filter of the same text is another search.
      const epoch = searchEpoch;
      const rows = await localResults(b, searchTargets, text, [...heldRows.keys()]);
      const before = new Set(emails.map((e) => e.id));
      const found = await foundByServer(b, new Set(rows.map((e) => e.id)));
      if (!current() || epoch !== searchEpoch) return;
      // A server's results may have arrived while those shown were read.
      const late = emails.filter((e) => serverFound.has(e.id) && !before.has(e.id));
      emails = found.length + late.length > 0 ? addResults(rows, [...found, ...late]) : rows;
    } else {
      const read = (offset: number, limit: number) =>
        name !== null ? viewPage(b, name, offset, limit) : box !== null ? folderPage(b, box, offset, limit) : Promise.resolve([]);
      const list = await readPages(read, () => Math.max(PAGE, emails.length), current);
      if (list === null) return;
      emails = name === "unread" ? releaseMoved(heldRows, list.rows) : list.rows;
      moreRows = list.more;
    }
    listLoading = false;
    if (arrivalPending !== null && arrivalPending === openedKey() && emails.length > 0) await openOnArrival();
    if (selection.ids.length > 0) {
      const kept = selection.ids.filter((id) => emails.some((e) => e.id === id));
      if (kept.length !== selection.ids.length) selection = { ...selection, ids: kept };
    }
    if (selected) {
      const id = selected.id;
      const row = emails.find((e) => e.id === id) ?? null;
      if (row) {
        selected = row;
        if (row.count !== undefined) void loadThread(row);
      } else if (!leaving.has(id)) {
        selected = null;
        message = null;
        thread = [];
      }
    }
  }

  /** Reads the conversation of a selected row; one message needs no list. */
  async function loadThread(row: EmailRow) {
    if (!bridge) return;
    try {
      const all = row.count === undefined ? [] : await bridge.listConversation(row.id);
      if (selected?.id === row.id) thread = all.length > 1 ? all : [];
    } catch {
      if (selected?.id === row.id) thread = [];
    }
  }

  /** Reads the account's automatic replies from the store; a sync updates them. */
  async function loadAutoReplies() {
    if (!bridge || !account) return;
    const id = account.id;
    try {
      const next = await bridge.getAutoReplies(id);
      if (account?.id === id) autoReplies = next;
    } catch {
      // The dialog button stays hidden; the next poll tries again.
    }
  }

  /** Reads the account's rules from the store; a sync updates them. */
  async function loadRules() {
    if (!bridge || !account) return;
    const id = account.id;
    try {
      const next = await bridge.getRules(id);
      if (account?.id === id) rulesState = next;
    } catch {
      // The dialog button stays hidden; the next poll tries again.
    }
  }

  /** The Sync command and F9: a list by read state shows only what matches it again, but for what is open or selected (card ux-132), and the accounts sync. */
  function syncNow(): Promise<void> {
    void releaseHeld().catch(() => undefined);
    return sync();
  }

  /** Releases what is held, except the messages of the open row and of the selected ones. */
  async function releaseHeld() {
    if (!bridge || heldRows.size === 0) return;
    const b = bridge;
    // What is read while the conversations are looked up stays held.
    const before = [...heldRows.keys()];
    const rows = emails.filter((e) => e.id === selected?.id || selection.ids.includes(e.id));
    const keep = new Set(rows.map((r) => r.id));
    for (const r of rows) if ((r.count ?? 1) > 1) for (const m of await b.listConversation(r.id)) keep.add(m.id);
    for (const id of before) if (!keep.has(id)) heldRows.delete(id);
    await refresh();
  }

  /**
   * Sync (F9): every own account in turn, through the same call as before,
   * or the `only` accounts given. Each sync flushes the account's queue
   * (the Outbox) first. Esc stops before the next account.
   */
  async function sync(only?: Account[]): Promise<void> {
    if (!bridge || syncing || offline) return;
    const b = bridge;
    const targets = only ?? ownAccounts(accounts);
    if (targets.length === 0) return;
    syncing = true;
    syncStop = false;
    syncError = null;
    let failure: unknown = null;
    let stored = 0;
    try {
      for (const [i, a] of targets.entries()) {
        if (syncStop) break;
        syncProgress = { name: a.name, at: i + 1, total: targets.length, stored };
        try {
          // Sync, F9, start-up and connectivity back read everything; an
          // account just opened leaves the side steps to the shell's
          // schedule (card p2-35).
          stored += (await b.syncAccount(a.id, { all: only === undefined })).stored;
          syncedAt.set(a.id, Date.now());
        } catch (e) {
          failure ??= e;
        }
      }
      if (failure === null && !syncStop) lastSync = new Date();
      contactsVersion += 1;
      offlineSoon();
      if (account) {
        await refresh();
        await loadAutoReplies();
        await loadRules();
      }
      if (failure !== null) syncError = syncFailure(failure);
    } catch (e) {
      syncError = syncFailure(e);
    } finally {
      syncing = false;
      syncProgress = null;
      listLoading = false;
      const next = openedWhileSyncing;
      openedWhileSyncing = null;
      if (next && account?.id === next.id) void syncOpened(next);
    }
  }

  // ---- "When a folder opens" (card ux-29) ----------------------------------------

  /** The message last open in each folder, kept on this computer. */
  let lastOpened = loadLastOpened(() => localStorage);
  /** Folders opened earlier in this run: returning to one shows the message that was open. */
  const visitedFolders = new Set<string>();
  /** A folder that opened empty while the first sync ran: its first rows are opened like the rest. */
  let arrivalPending: string | null = null;

  /** The memory key of what the list shows: a Search folder, a unified view or a folder; none for a typed search. */
  function openedKey(): string | null {
    if (searched !== null) return account && activeSaved !== null ? memoryKey.saved(account.id, activeSaved) : null;
    if (view !== null) return memoryKey.view(view);
    return mailboxId !== null ? memoryKey.mailbox(mailboxId) : null;
  }

  /**
   * Opens the message the preference names in the list just loaded, if
   * nothing is selected. It is opened without moving to the reader and
   * without taking the keyboard focus from the folder pane.
   */
  async function openOnArrival() {
    const key = openedKey();
    arrivalPending = null;
    if (key === null || selected !== null || composing !== null) return;
    if (emails.length === 0 && syncing) {
      arrivalPending = key;
      return;
    }
    const remembered = lastOpened.find(([k]) => k === key)?.[1] ?? null;
    const visited = visitedFolders.has(key);
    visitedFolders.add(key);
    const row = pickOnOpen({
      choice: prefs.whenFolderOpens,
      readingPane: prefs.readingPane !== "off",
      rows: emails,
      multiple: multi,
      searching: searched !== null && activeSaved === null,
      opensComposer: currentMailbox?.role === "drafts" && searched === null,
      remembered,
      visitedThisRun: visited,
    });
    if (!row) return;
    const full = emails.find((e) => e.id === row.id);
    if (!full) return;
    selection = { ids: [], anchor: full.id };
    await open(full, false);
    await tick();
    list?.reveal(full.id);
  }

  async function selectMailbox(id: number, keepFilter = false) {
    if (!bridge) return;
    if (!keepFilter) readFilter = "all";
    heldRows.clear();
    clearSearch();
    view = null;
    mailboxId = id;
    selected = null;
    message = null;
    thread = [];
    confirmDestroy = false;
    exhaustedAt = null;
    moreRows = false;
    selection = { ids: [], anchor: null };
    viewing = false;
    foldersOpen = false;
    listLoading = true;
    try {
      const rows = await folderPage(bridge, id, 0, PAGE);
      if (mailboxId === id) {
        emails = rows;
        moreRows = rows.length === PAGE;
      }
    } finally {
      if (mailboxId === id) listLoading = false;
    }
    if (mailboxId === id) await openOnArrival();
  }

  /**
   * A page of the background download reached the store (D49): the folder's
   * counts change, and the open folder's list may go on from where it ended.
   */
  async function coverageChanged(e: MailCoverage) {
    if (!bridge) return;
    offlineSoon();
    void viewCovered(e);
    if (account?.id !== e.accountId) {
      const boxes = folderSets[e.accountId];
      if (boxes) folderSets = { ...folderSets, [e.accountId]: withCoverage(boxes, e) };
      return;
    }
    mailboxes = withCoverage(mailboxes, e);
    if (e.mailboxId !== mailboxId || searched !== null) return;
    if (emails.length === 0 && e.stored > 0 && !listLoading) {
      const id = e.mailboxId;
      const rows = await folderPage(bridge, id, 0, PAGE);
      if (mailboxId === id && searched === null && emails.length === 0) {
        emails = rows;
        moreRows = rows.length === PAGE;
      }
    } else if (exhaustedAt !== null && exhaustedAt === emails.length) {
      // The list stopped at the end of what was stored; let it ask again.
      exhaustedAt = null;
    }
  }

  /** The same for an open unified view, which ends where the store does: it asks again (card ux-130). */
  async function viewCovered(e: MailCoverage) {
    if (view === null || searched !== null || listLoading || !viewAccounts.includes(e.accountId)) return;
    if (view === "inboxes" && !accountFolders(e.accountId).some((m) => m.id === e.mailboxId && m.role === "inbox")) return;
    if (emails.length === 0) await refresh();
    else {
      exhaustedAt = null;
      moreRows = true;
    }
  }

  /** The folder the list shows, which the background download takes first (D49). */
  $effect(() => {
    const focus = module === "mail" && searched === null ? mailboxId : null;
    // The web client has no background download to steer (D49, slice 5).
    if (bridge && !bridge.backfillOnScroll) void bridge.focusMailbox(focus).catch(() => {});
  });

  /** Shows more of the folder: stored rows first, then older ones from the server. */
  async function loadMore() {
    if (view !== null) return loadMoreOfView(view);
    if (!bridge || mailboxId === null || loadingOlder) return;
    const id = mailboxId;
    loadingOlder = true;
    actionError = null;
    try {
      const b = bridge;
      const older = () => readMore((offset, limit) => folderPage(b, id, offset, limit), emails, PAGE);
      let next = await older();
      if (next.rows.length === 0 && currentMailbox && !folderComplete(currentMailbox)) {
        if (backfills(currentMailbox) && !bridge.backfillOnScroll) {
          // The folder is downloaded in the background (D49): reaching its
          // end puts it first, even while the background is paused, and its
          // rows come with `mail-coverage`.
          await bridge.focusMailbox(id, true);
        } else {
          // Without a background download (the web client, D49 slice 5) the
          // page comes now; the folder's counts follow it.
          await bridge.loadOlder(id);
          if (account) mailboxes = await bridge.listMailboxes(account.id);
          next = await older();
        }
      }
      if (mailboxId === id && searched === null) append(next);
    } catch (e) {
      exhaustedAt = emails.length;
      actionError = errorText(e);
    } finally {
      loadingOlder = false;
    }
  }

  /** Adds the rows after the listed ones; the list may have been read again meanwhile. */
  function append(next: Rows) {
    const known = new Set(emails.map((e) => e.id));
    const fresh = next.rows.filter((e) => !known.has(e.id));
    if (fresh.length === 0) exhaustedAt = emails.length;
    emails = [...emails, ...fresh];
    moreRows = next.more;
  }

  /** The next page of a unified view; the store holds all of it, so nothing is fetched (D50). */
  async function loadMoreOfView(name: UnifiedName) {
    if (!bridge || loadingOlder) return;
    loadingOlder = true;
    try {
      const b = bridge;
      const next = await readMore((offset, limit) => viewPage(b, name, offset, limit), emails, PAGE);
      if (view === name && searched === null) append(next);
    } catch (e) {
      exhaustedAt = emails.length;
      actionError = errorText(e);
    } finally {
      loadingOlder = false;
    }
  }

  /**
   * Marks an opened message as read at once, after the chosen delay, or never.
   * For a conversation, every message the view shows expanded at open is
   * marked (ux-58); collapsed ones are read when expanded.
   */
  function scheduleRead(row: EmailRow) {
    clearTimeout(readTimer);
    const conversation = row.count !== undefined && row.count > 1;
    if (!row.unread && !(conversation && (row.unreadCount ?? 0) > 0)) return;
    const plan = readPlan(prefs.markReadAfter);
    if (plan.kind === "now") void markOpenedRead(row);
    else if (plan.kind === "after") {
      readTimer = setTimeout(() => {
        const current = selected;
        if (current?.id === row.id && !multi && !composing) void markOpenedRead(current);
      }, plan.ms);
    }
  }

  /** Marks the unread messages a conversation opened expanded, or the single message, as read. */
  async function markOpenedRead(row: EmailRow) {
    if (row.count === undefined || row.count < 2 || !bridge) return changeRead(row, true);
    let all: EmailRow[];
    try {
      all = selected?.id === row.id && thread.length > 1 ? thread : await bridge.listConversation(row.id);
    } catch {
      return;
    }
    // The user may have moved on while the conversation was read from the store.
    if (selected?.id !== row.id || multi || composing) return;
    const ids = new Set(unreadOnOpen(all, recall(conversationKey(all))));
    if (ids.size === 0) return;
    for (const id of ids) hold(row, id, true);
    await change(async (b) => {
      for (const id of ids) await b.setRead(id, true);
    });
  }

  /** `view` is false for a move through the list by keyboard, which must not leave the list in one-pane layouts. */
  async function open(row: EmailRow, show = true) {
    if (!bridge) return;
    clearTimeout(stepTimer);
    confirmDestroy = false;
    actOn(row);
    if (show) viewing = true;
    if (currentMailbox?.role === "drafts" && searched === null) {
      const draftId = await bridge.draftForEmail(row.id);
      const draft = draftId === null ? null : await bridge.loadDraft(draftId);
      if (draftId !== null && draft && !draft.sending) {
        selected = row;
        openDraft(draftId);
        return;
      }
    }
    composing = null;
    selected = row;
    const key = openedKey();
    if (key !== null) lastOpened = rememberOpened(() => localStorage, lastOpened, key, row.id);
    thread = [];
    message = null;
    messageError = null;
    messageNotDownloaded = false;
    messageLoading = true;
    // Only the newest message is open; older unread ones are read when expanded.
    if (row.count !== undefined) void loadThread(row);
    scheduleRead(row);
    try {
      const loaded = await bridge.loadMessage(row.id);
      if (selected?.id === row.id) message = loaded;
    } catch (e) {
      if (selected?.id === row.id) {
        messageError = errorText(e);
        messageNotDownloaded = errorKindOf(e) === "network" || offline;
      }
    } finally {
      if (selected?.id === row.id) messageLoading = false;
    }
  }

  /** Loads the remote images of the open message, or trusts its sender or domain from now on (D52). */
  async function showImages(row: EmailRow, choice: ImageChoice) {
    if (!bridge) return;
    const b = bridge;
    const m = message;
    await act(async () => {
      const sender = m?.from[0]?.email;
      if (choice === "sender" && sender) await b.allowImagesFrom(sender);
      if (choice === "domain" && m?.trustDomain) await b.allowImagesFromDomain(m.trustDomain);
      const loaded = await b.loadMessage(row.id, choice === "message");
      if (selected?.id === row.id) message = loaded;
    });
  }

  async function added(a: Account) {
    if (!bridge) return;
    setAccounts(await bridge.listAccounts());
    await openAccount(a);
    void loadFolderSets();
  }

  // ---- changes to messages --------------------------------------------------

  /**
   * Runs a change (stored at once, sent by the queue) and shows the result.
   * A list across accounts may have changed messages of every account in it,
   * so their folder counts are read again too (card ux-76).
   */
  async function change(work: (b: CoreBridge) => Promise<void>) {
    if (!bridge) return;
    const b = bridge;
    const across = listAcross;
    await alone(() =>
      act(async () => {
        try {
          await work(b);
        } finally {
          // Also after a failure: part of the change may be stored.
          await refreshNow();
        }
        if (across) await loadFolderSets();
      }),
    );
  }

  /** Runs `work` with every other refresh of the list put off to its end (card ux-129). */
  async function alone(work: () => Promise<void>) {
    changing++;
    try {
      await work();
    } finally {
      changing--;
      if (changing === 0 && refreshOwed) {
        refreshOwed = false;
        void refreshNow().catch(() => undefined);
      }
    }
  }

  function changeRead(row: EmailRow, read: boolean) {
    hold(row, row.id, read);
    return change((b) => b.setRead(row.id, read));
  }

  /** Mark read on a conversation marks all its unread messages; mark unread acts on the newest. */
  async function changeConversationRead(row: EmailRow, read: boolean): Promise<number[]> {
    const changed: number[] = [];
    await change(async (b) => {
      // The open conversation is already loaded; another row's (context menu) is read from the store.
      const all = !read || row.count === undefined || row.count < 2
        ? [row]
        : selected?.id === row.id && thread.length > 1
          ? thread
          : await b.listConversation(row.id);
      for (const t of read ? all.filter((x) => x.unread) : all) {
        hold(row, t.id, read);
        await b.setRead(t.id, read);
        // Only a real change is undone: marking an unread message unread is not.
        if (read || !t.unread) changed.push(t.id);
      }
    });
    return changed;
  }

  function changeFlag(row: EmailRow, flagged: boolean) {
    // A conversation row flags every message of the conversation in this folder.
    const box = rowFolder(row);
    if (conversational && row.count !== undefined && box !== null) {
      return change((b) => b.setConversationFlagged(row.id, box, flagged));
    }
    return change((b) => b.setFlagged(row.id, flagged));
  }

  /**
   * Contact photos of the listed senders (card p4-22), by lower-case address;
   * looked up in the store as rows arrive, kept for the window's lifetime and
   * cleared when contacts change.
   */
  let rowPhotos = $state<Record<string, string>>({});
  const askedPhotos = new Set<string>();
  let photosVersion = -1;
  $effect(() => {
    const b = bridge;
    if (!b || !prefs.senderImages || !b.contactPhotos) return;
    if (photosVersion !== contactsVersion) {
      photosVersion = contactsVersion;
      askedPhotos.clear();
    }
    const wanted = [...new Set(emails.map((e) => e.from[0]?.email.toLowerCase()).filter((a): a is string => !!a))].filter(
      (a) => !askedPhotos.has(a),
    );
    if (wanted.length === 0) return;
    for (const a of wanted) askedPhotos.add(a);
    b.contactPhotos(wanted)
      .then((found) => {
        if (found && Object.keys(found).length > 0) rowPhotos = { ...rowPhotos, ...found };
      })
      .catch(() => undefined);
  });
  /** Whether a row's change covers its conversation in the folder `from`. */
  function asConversation(row: EmailRow, from: number | null): boolean {
    return conversational && row.count !== undefined && from !== null;
  }

  /** Snoozes rows until `at` (card ux-56, D61): out of the folder now, back in the Inbox then. */
  async function snoozeRows(rows: EmailRow[], at: number) {
    const done = await removeRows(rows, async (b) => {
      for (const row of rows) {
        const from = rowFolder(row);
        await b.snoozeEmail(row.id, from, at, asConversation(row, from));
      }
    });
    if (done && !actionError) toast = { text: `${rows.length === 1 ? "Snoozed" : `${rows.length} snoozed`} until ${choiceHint(at, new Date())}.` };
  }

  /** Brings snoozed rows back to the Inbox now (card ux-56). */
  async function unsnoozeRows(rows: EmailRow[]) {
    const done = await removeRows(rows, async (b) => {
      for (const row of rows) await b.unsnoozeEmail(row.id);
    });
    if (done && !actionError) toast = { text: rows.length === 1 ? "Moved back to the Inbox." : `${rows.length} moved back to the Inbox.` };
  }

  /** Pins or unpins rows (card ux-56, D61): pinned rows are listed first in their folders. */
  async function pinRows(rows: EmailRow[], pinned: boolean) {
    await change(async (b) => {
      for (const r of rows) {
        const from = rowFolder(r);
        await b.pinEmail(r.id, from, pinned, asConversation(r, from));
      }
    });
  }

  /** Mutes or unmutes a conversation (card p4-22, D46): `$muted` on every message of it. */
  async function changeMute(row: EmailRow, muted: boolean) {
    await change((b) => b.muteConversation(row.id, muted));
    toast = { text: muted ? "Conversation muted. New messages in it go to Archive." : "Conversation unmuted." };
  }

  /**
   * Opens the row that follows rows which left the list (card ux-49): the
   * one below the last of them, else the one above. `next` was chosen from
   * the list before the change; the list was read again since. `inList`:
   * the focus was in the list before the change took the focused row away.
   */
  async function openNext(next: number | null, inList: boolean) {
    selected = null;
    message = null;
    thread = [];
    const row = next === null ? undefined : emails.find((e) => e.id === next);
    if (!row) return;
    selection = { ids: [], anchor: row.id };
    await open(row, viewing);
    list?.reveal(row.id);
    if (inList) focusRow(row.id);
  }

  function removed(row: EmailRow, work: (b: CoreBridge) => Promise<void>): Promise<boolean> {
    return removeRows([row], work);
  }

  /**
   * Runs a change that takes rows out of the list: they leave together, then
   * one other row opens (cards ux-49, ux-129). False if nothing was done,
   * because an earlier change is taking all of them out already.
   */
  async function removeRows(rows: EmailRow[], work: (b: CoreBridge) => Promise<void>): Promise<boolean> {
    // Taken before the change: the refresh that follows it reads the list again.
    const ids = rows.map((r) => r.id);
    // The same key again before the rows have left: they are on their way.
    if (ids.length > 0 && ids.every((id) => leaving.has(id))) return false;
    const several = rows.length > 1;
    const wasOpen = () => selected !== null && ids.includes(selected.id);
    const opens = several || wasOpen();
    const inList = listHasFocus();
    const next = nextAfterRemoval(emails.map((e) => e.id), ids);
    for (const id of ids) leaving.add(id);
    await alone(async () => {
      try {
        await change(work);
        const gone = ids.some((id) => !emails.some((e) => e.id === id));
        // A message that is not the selected one (context menu, drag) leaves the selection alone,
        // and so does another one opened while the change was stored.
        // One of the rows opened meanwhile gives way like one open before.
        if (gone && (wasOpen() || (opens && selected === null))) void openNext(next, inList);
      } finally {
        for (const id of ids) leaving.delete(id);
      }
    });
    return true;
  }

  /** Saves or opens an attachment; returns the text to show as status. */
  async function attachmentAction(emailId: number, index: number, open: boolean): Promise<string | null> {
    if (!bridge) return null;
    try {
      const name = await bridge.saveAttachment(emailId, index, open);
      if (name === null) return null;
      return open ? `Opened ${name}.` : `Saved ${name}.`;
    } catch (e) {
      return e instanceof Error ? e.message : String(e);
    }
  }

  /** A move that can be taken back: where each row came from and went to. */
  interface Moved {
    row: EmailRow;
    from: number;
    to: number;
    conversation: boolean;
  }

  /**
   * Shows the Undo notice for moves that went through. Undo queues the
   * opposite move through the operation queue like any other change; the core
   * has no way to hold a queued change back, so the first move is sent as usual.
   * For a conversation, messages already in the destination move back too.
   */
  function offerUndo(text: string, moved: Moved[]) {
    if (actionError !== null || moved.length === 0) return;
    const undo = remember(text, () =>
      change(async (b) => {
        for (const m of moved) {
          if (m.conversation) await b.moveConversation(m.row.id, m.to, m.from);
          else await b.moveEmail(m.row.id, m.to, m.from);
        }
      }),
    );
    toast = {
      text,
      undo: () => {
        toast = null;
        undo();
      },
    };
  }

  /**
   * Keeps `work` as what Cmd/Ctrl+Z undoes (card ux-17) and returns the undo,
   * which runs once, whether from the notice or the key.
   */
  function remember(text: string, work: () => Promise<void>): () => void {
    let done = false;
    const entry: LastUndo = {
      text,
      at: Date.now(),
      run: () => {
        if (done) return;
        done = true;
        if (lastUndo === entry) lastUndo = null;
        void work();
      },
    };
    lastUndo = entry;
    return entry.run;
  }

  /** An Undo notice for a change made in the calendar (card ux-114): the same toast and the same Cmd/Ctrl+Z as Mail. */
  function offerCalendarUndo(text: string, work: () => void) {
    const undo = remember(text, async () => work());
    toast = {
      text,
      undo: () => {
        toast = null;
        undo();
      },
    };
  }

  /** Cmd/Ctrl+Z: undoes the last move, delete, flag or read change (card ux-17). */
  function undoLast() {
    const last = undoable(lastUndo, Date.now());
    if (!last) {
      lastUndo = null;
      toast = { text: "Nothing to undo" };
      return;
    }
    last.run();
    toast = { text: `Undone: ${last.text}` };
  }

  /**
   * Flags or clears the flag of rows, or marks them read or unread, and keeps
   * the opposite change for Cmd/Ctrl+Z. A conversation row is set back as a
   * whole: its messages all take the row's earlier state.
   */
  async function flagRows(rows: EmailRow[], flagged: boolean) {
    const before = rows.map((r) => ({ row: r, flagged: r.flagged }));
    for (const r of rows) await changeFlag(r, flagged);
    if (actionError !== null) return;
    remember(flagged ? "Flag" : "Clear flag", async () => {
      for (const b of before) if (b.flagged !== flagged) await changeFlag(b.row, b.flagged);
    });
  }

  async function readRows(rows: EmailRow[], read: boolean) {
    const changed: { row: EmailRow; id: number }[] = [];
    for (const r of rows) for (const id of await changeConversationRead(r, read)) changed.push({ row: r, id });
    if (actionError !== null || changed.length === 0) return;
    remember(read ? "Mark as read" : "Mark as unread", () =>
      change(async (b) => {
        for (const c of changed) {
          hold(c.row, c.id, !read);
          await b.setRead(c.id, !read);
        }
      }),
    );
  }

  const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

  async function moveRow(row: EmailRow, to: number) {
    const from = rowFolder(row);
    const name = accountFolders(rowAccount(row)).find((m) => m.id === to)?.name ?? "folder";
    // A conversation row moves every message of the conversation in this folder.
    if (conversational && row.count !== undefined && from !== null) {
      if (!(await removed(row, (b) => b.moveConversation(row.id, from, to)))) return;
      offerUndo(`Moved to ${name}`, [{ row, from, to, conversation: true }]);
      return;
    }
    if (!(await removed(row, (b) => b.moveEmail(row.id, from, to)))) return;
    if (from !== null) offerUndo(`Moved to ${name}`, [{ row, from, to, conversation: false }]);
  }

  /** Delete or archive, or move, every selected row; one notice undoes all of it. */
  async function bulk(
    action: "delete" | "archive" | "move" | "read" | "flag",
    anchor?: HTMLElement | null,
    target?: number,
    given?: EmailRow[],
  ) {
    const rows = given ?? selectedRows;
    if (!bridge || rows.length < 2) return;
    // Move to reaches the folders of one account only (D50).
    if (action === "move" && accountsOf(rows).length > 1) {
      actionError = `${MOVE_ONE_ACCOUNT}.`;
      return;
    }
    if (action === "move" && target === undefined) {
      actOn(rows[0]!);
      const at = (anchor ?? document.querySelector<HTMLElement>(".summary"))?.getBoundingClientRect();
      menu = { row: rows[0]!, x: at?.left ?? 0, y: at?.bottom ?? 0, moving: true, bulk: true };
      return;
    }
    if (action === "read") {
      const unread = rows.some((r) => r.unread || (r.unreadCount ?? 0) > 0);
      await readRows(rows, unread);
      return;
    }
    if (action === "flag") {
      const flag = !rows.every((r) => r.flagged);
      await flagRows(rows, flag);
      return;
    }
    // Each row goes to a folder of its own account: in a unified view the
    // rows may come from several (D50); every change is queued on its own.
    const plan = archivePlan(rows, (id) => accountFolders(id ?? account?.id ?? null).find((m) => m.role === "archive")?.id ?? null, (id) => accounts.find((a) => a.id === id)?.name ?? "");
    const destination = (r: EmailRow): number | null =>
      action === "archive" ? (plan.moves.find((m) => m.row === r)?.to ?? null) : action === "delete" ? roleFolderOf(r, "trash") : (target ?? null);
    const moved: Moved[] = [];
    selection = { ids: [], anchor: null };
    // The row after the last removed one opens, as after a single delete (card ux-49).
    const done = await removeRows(rows, async (b) => {
      for (const r of rows) {
        const from = rowFolder(r);
        const to = destination(r);
        if (action === "archive" && to === null) continue;
        const conversation = conversational && r.count !== undefined && from !== null;
        if (action === "delete") {
          if (conversation) await b.deleteConversation(r.id, from!);
          else await b.deleteEmail(r.id);
        } else if (to !== null) {
          if (conversation) await b.moveConversation(r.id, from!, to);
          else await b.moveEmail(r.id, from, to);
        }
        if (from !== null && to !== null) moved.push({ row: r, from, to, conversation });
      }
    });
    if (!done) return;
    const n = action === "archive" ? plan.moves.length : rows.length;
    const first = rows.find((r) => destination(r) !== null);
    const name = first ? (accountFolders(rowAccount(first)).find((m) => m.id === destination(first))?.name ?? "folder") : "folder";
    offerUndo(action === "delete" ? `${n} ${plural(n, "message", "messages")} deleted` : `${n} ${plural(n, "message", "messages")} moved to ${name}`, moved);
    if (action === "archive" && plan.note) {
      // Shown after the Undo notice, which it replaces when nothing moved.
      toast = moved.length > 0 && toast?.undo ? { ...toast, text: `${toast.text}. ${plan.note}` } : { text: plan.note };
    }
  }

  function rowClick(row: EmailRow, keys: ClickKeys) {
    const next = clickSelection(emails.map((e) => e.id), selection, selected?.id ?? null, row.id, keys);
    if (next === null) {
      selection = { ids: [], anchor: row.id };
      void open(row);
      return;
    }
    selection = next;
    if (next.ids.length === 1) {
      const only = emails.find((e) => e.id === next.ids[0]);
      selection = { ids: [], anchor: next.anchor };
      if (only) void open(only);
    } else if (next.ids.length === 0) {
      selection = { ids: [], anchor: null };
    } else {
      composing = null;
      clearTimeout(readTimer);
    }
  }

  function quick(row: EmailRow, action: "delete" | "archive" | "flag" | "read") {
    if (action === "delete") void deleteRow(row);
    else if (action === "archive") archiveRow(row);
    else if (action === "flag") void flagRows([row], !row.flagged);
    else void readRows([row], row.unread || (row.unreadCount ?? 0) > 0);
  }

  /** Back from the reading pane to the list in one-pane layouts. */
  function back() {
    viewing = false;
  }

  /** Delete: to Deleted Items; in Deleted Items, permanently after a
   * confirmation; a draft of this app is discarded as a draft. */
  async function deleteRow(row: EmailRow) {
    if (!bridge) return;
    if (currentMailbox?.role === "trash" && searched === null) {
      // The confirmation is shown in the reading pane, so the message is opened first.
      if (selected?.id !== row.id) await open(row);
      confirmDestroy = true;
      return;
    }
    if (currentMailbox?.role === "drafts" && searched === null) {
      const draftId = await bridge.draftForEmail(row.id);
      if (draftId !== null) {
        composing = null;
        await removed(row, (b) => b.discardDraft(draftId));
        await refreshOutbox();
        return;
      }
    }
    const box = rowFolder(row);
    const trash = roleFolderOf(row, "trash");
    const from = box;
    if (conversational && row.count !== undefined && box !== null) {
      if (!(await removed(row, (b) => b.deleteConversation(row.id, box)))) return;
      if (trash !== null) offerUndo("Conversation deleted", [{ row, from: box, to: trash, conversation: true }]);
      return;
    }
    if (!(await removed(row, (b) => b.deleteEmail(row.id)))) return;
    if (trash !== null && from !== null) offerUndo("Message deleted", [{ row, from, to: trash, conversation: false }]);
  }

  function destroySelected() {
    const row = selected;
    confirmDestroy = false;
    if (row) void removed(row, (b) => b.destroyEmail(row.id));
  }

  // ---- search ---------------------------------------------------------------

  /** The field's text changed. Mail is searched only while Mail is open; events and contacts always. */
  function queryInput() {
    if (module === "mail") searchInput();
    pimInput();
  }

  function pimInput() {
    clearTimeout(pimTimer);
    const text = query.trim();
    if (text === "") {
      pimSerial++;
      pimResults = noPimResults;
      pimSearching = false;
      return;
    }
    pimOpen = true;
    pimSearching = true;
    pimTimer = setTimeout(() => void pimSearch(text), PIM_SEARCH_DELAY_MS);
  }

  async function pimSearch(text: string) {
    if (!bridge || !account) {
      pimSearching = false;
      return;
    }
    const serial = ++pimSerial;
    try {
      const found = await bridge.searchPim(account.id, text, Intl.DateTimeFormat().resolvedOptions().timeZone);
      if (serial === pimSerial) pimResults = found;
    } catch {
      if (serial === pimSerial) pimResults = noPimResults;
    } finally {
      if (serial === pimSerial) pimSearching = false;
    }
  }

  function closePimPanel() {
    pimOpen = false;
  }

  function pimShowEvent(hit: EventHit) {
    pimOpen = false;
    module = "calendar";
    eventToShow = { eventId: hit.eventId, recurrenceId: hit.recurrenceId, at: Date.now() };
  }

  function pimShowContact(hit: ContactHit) {
    pimOpen = false;
    if (account) showContact(account.id, hit.id);
  }

  /** From Calendar or Contacts: the same words, searched in mail. */
  function pimSearchMail() {
    const text = query.trim();
    pimOpen = false;
    module = "mail";
    if (text !== "") void search(text);
  }

  function clearSearch() {
    clearTimeout(searchTimer);
    searchSerial++;
    searchEpoch++;
    typedSearch.drop();
    heldSearch = null;
    heldRows.clear();
    query = "";
    searched = null;
    filters = {};
    datePreset = "any";
    activeSaved = null;
    filterEpoch++;
    searchingServer = false;
    searchNote = null;
    scopeChoice = null;
    searchTargets = [];
    searchHome = null;
  }

  /**
   * Leaves the search for the folder or view it started from, and that
   * folder's account when a row of another account was made current (D68).
   */
  function backFromSearch() {
    const home = searchHome;
    clearSearch();
    if (view !== null) void selectView(view, false, viewOnly);
    else {
      if (home !== null && account?.id !== home) actOnAccount(home);
      if (mailboxId !== null) void selectMailbox(mailboxId);
    }
  }

  function searchInput() {
    clearTimeout(searchTimer);
    activeSaved = null;
    if (query.trim() === "" && !filtersActive(filters)) {
      backFromSearch();
      return;
    }
    const text = query.trim();
    const serial = ++searchSerial;
    typedSearch.request({ text, epoch: searchEpoch });
    searchTimer = setTimeout(() => void typingPaused(text, serial), SERVER_SEARCH_DELAY_MS);
  }

  /** A filter changed: the search runs again at once, with the text that is shown. */
  function filtersChanged(next: SearchFilters) {
    filters = next;
    activeSaved = null;
    clearTimeout(searchTimer);
    if (query.trim() === "" && !filtersActive(filters)) {
      backFromSearch();
      return;
    }
    void search(query.trim());
  }

  /** The scope changed (D68): the search runs again at once, from the account it started from. */
  function scopeChanged(next: SearchScope) {
    scopeChoice = next;
    activeSaved = null;
    clearTimeout(searchTimer);
    if (searchHome !== null && account?.id !== searchHome && view === null) actOnAccount(searchHome);
    void search(query.trim());
  }

  /** The local results of the targets: one account through `searchLocal`, several merged by the shell; `held` ones pass the Unread toggle. */
  async function localResults(b: CoreBridge, targets: SearchTarget[], text: string, held: number[] = []): Promise<EmailRow[]> {
    if (targets.length === 0) return [];
    const asked = filters.unread && held.length > 0 ? { ...filters, held } : filters;
    const [only] = targets;
    if (targets.length === 1 && only) return b.searchLocal(only.accountId, text, targetFilters(asked, only));
    return b.searchLocalIn(targets, text, { ...asked, mailboxId: null });
  }

  /** A search run whole and at once (a filter, the scope, a saved search): the store, then the server. */
  async function search(text: string) {
    if (!bridge || !account) return;
    const serial = ++searchSerial;
    const epoch = ++searchEpoch;
    typedSearch.drop();
    heldSearch = null;
    await showLocal(text, epoch, false);
    if (serial !== searchSerial || searched !== text) return;
    // A Search folder opens like a folder; a search the person typed does not (card ux-29).
    if (activeSaved !== null) await openOnArrival();
    await askServer(text, serial);
  }

  /**
   * Shows what the store has for `text`. While the user types, nothing found
   * leaves the list as it is until the typing stops, so that the list does not
   * empty between two keys and fill again with the server's results.
   */
  async function showLocal(text: string, epoch: number, typing: boolean) {
    if (!bridge || !account) return;
    const targets = scopeTargets(
      scope,
      scopeContext,
      viewAccounts,
      (id) => accountFolders(id).find((m) => m.role === "inbox")?.id ?? null,
      filters.mailboxId,
    );
    let found: EmailRow[] = [];
    let failure: string | null = null;
    try {
      found = await localResults(bridge, targets, text);
    } catch (e) {
      failure = errorText(e);
    }
    if (epoch !== searchEpoch) return;
    if (typing && failure === null && found.length === 0) {
      heldSearch = text;
      return;
    }
    heldSearch = null;
    applyLocal(text, targets, found, failure);
  }

  function applyLocal(text: string, targets: SearchTarget[], found: EmailRow[], failure: string | null) {
    if (searched === null) {
      searchHome = account?.id ?? null;
      void loadOfflineMail();
    }
    searched = text;
    searchTargets = targets;
    searchNote = failure;
    localFailed = failure !== null;
    selected = null;
    message = null;
    heldRows.clear();
    if (failure === null) {
      emails = found;
      serverFound.clear();
    }
  }

  /** The typing stopped: the held empty result is shown and the server is asked. */
  async function typingPaused(text: string, serial: number) {
    await typedSearch.idle();
    if (serial !== searchSerial) return;
    if (heldSearch === text) await showLocal(text, searchEpoch, false);
    if (serial !== searchSerial || searched !== text) return;
    await askServer(text, serial);
  }

  /** Each account's server results, added to the local ones when they arrive. */
  async function askServer(text: string, serial: number) {
    // The server searches text only; with filters alone there is nothing to ask it.
    if (text === "" || !bridge || localFailed) {
      searchingServer = false;
      return;
    }
    const b = bridge;
    const targets = searchTargets;
    const across = new Set(targets.map((t) => t.accountId)).size > 1;
    searchingServer = true;
    const failed: string[] = [];
    await Promise.all(
      targets.map(async (t) => {
        try {
          const found = await b.searchServer(t.accountId, text, targetFilters(filters, t));
          if (serial !== searchSerial) return;
          const listed = new Set(emails.map((e) => e.id));
          for (const e of found) if (!listed.has(e.id)) serverFound.add(e.id);
          emails = addResults(emails, across ? withAccount(found, t.accountId) : found);
        } catch {
          failed.push(accounts.find((a) => a.id === t.accountId)?.name ?? "an account");
        }
      }),
    );
    if (serial !== searchSerial) return;
    searchingServer = false;
    searchNote = serverFailedNote(failed, targets.length);
  }

  // ---- keyboard ---------------------------------------------------------------

  /** The macOS actions of card ux-22 that need the focus in a mail pane. */
  const MAC_PANE_ACTIONS = new Set<ShortcutAction>(["markRead", "markUnread", "markAllRead", "followUp", "followReminder", ...FOLLOW_KEYS.keys()]);

  /** True when the keyboard focus is in the folders, the message list or the reading pane, or nowhere in particular. */
  function paneFocus(): boolean {
    const el = document.activeElement;
    if (!(el instanceof Element) || el === document.body) return true;
    return el.closest("#pane-folders, #pane-list, #pane-reader") !== null;
  }

  function typing(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
  }

  /** The arrow keys' open of the highlighted row, waiting for the keys to rest (card ux-49). */
  let stepTimer: ReturnType<typeof setTimeout> | undefined;

  function listHasFocus(): boolean {
    return document.activeElement instanceof Element && document.activeElement.closest("#pane-list") !== null;
  }

  /** Moves the keyboard focus to a row once it is rendered (the list renders only the rows in view). */
  function focusRow(id: number) {
    void tick().then(() => document.getElementById(`row-${id}`)?.focus({ preventScroll: true }));
  }

  /**
   * Up and Down (card ux-49): the highlight, the reading pane's header and
   * the scroll position follow at once; the body is loaded, rendered and
   * marked read only once the keys rest for `STEP_OPEN_MS`, so a held key
   * does none of that for the rows it passes.
   */
  function step(by: number) {
    if (emails.length === 0) return;
    const i = selected ? emails.findIndex((e) => e.id === selected?.id) : -1;
    const next = emails[Math.min(Math.max(i + by, 0), emails.length - 1)];
    if (!next || next.id === selected?.id) return;
    const inList = listHasFocus();
    selection = { ids: [], anchor: next.id };
    confirmDestroy = false;
    clearTimeout(readTimer);
    selected = next;
    thread = [];
    message = null;
    messageError = null;
    messageNotDownloaded = false;
    messageLoading = true;
    list?.reveal(next.id);
    if (inList) focusRow(next.id);
    clearTimeout(stepTimer);
    const show = viewing;
    stepTimer = setTimeout(() => {
      if (selected?.id === next.id && !multi) void open(next, show);
    }, STEP_OPEN_MS);
  }

  /** Runs a shortcut's action. Message actions need a selected message. */
  function run(action: ShortcutAction, row: EmailRow | null): boolean {
    switch (action) {
      case "new":
        newMessage();
        return true;
      case "sync":
        void syncNow();
        return true;
      case "next":
      case "previous":
        step(action === "next" ? 1 : -1);
        return true;
    }
    if (!row) return false;
    switch (action) {
      case "reply":
        reply("reply", row);
        return true;
      case "replyAll":
        reply("replyAll", row);
        return true;
      case "forward":
        reply("forward", row);
        return true;
      case "delete":
        void deleteRow(row);
        return true;
      case "markRead":
        void readRows([row], true);
        return true;
      case "markUnread":
        void readRows([row], false);
        return true;
      case "flag":
        void flagRows([row], !row.flagged);
        return true;
      case "moveTo":
        moveDialog = row;
        return true;
      case "contextMenu": {
        const box = document.getElementById(`row-${row.id}`)?.getBoundingClientRect();
        openMenu(row, (box?.left ?? 0) + 40, (box?.top ?? 0) + (box?.height ?? 0) / 2);
        return true;
      }
    }
    return false;
  }

  // ---- menu bar (macOS, ux-06) -------------------------------------------------

  const unreadRow = (r: EmailRow) => r.unread || (r.unreadCount ?? 0) > 0;

  /** The mail commands of the menu bar that apply now; sent to the shell when the list changes. */
  const menuEnabled = $derived(
    menuState({
      account: account !== null,
      mail: module === "mail",
      composing: composing !== null,
      selected: selected ? { unread: unreadRow(selected) } : null,
      multi: multi ? selectedRows.map((r) => ({ unread: unreadRow(r) })) : [],
      canDeleteMany: currentMailbox?.role !== "trash" && currentMailbox?.role !== "drafts",
      printable:
        module === "calendar" ||
        (module === "mail" && composing === null && !multi && selected !== null && message !== null),
    }),
  );
  let menuSent = "";
  $effect(() => {
    const key = menuEnabled.join(",");
    if (!bridge || key === menuSent) return;
    menuSent = key;
    void bridge.setMenuState([...menuEnabled]).catch(() => {});
  });

  /** A command from the Mail or Message menu: the same handlers as the command bar and the keys. */
  function menuCommand(action: string) {
    if (!isMenuAction(action) || !bridge) return;
    // The shell enables only what applies, but the state may have changed since.
    if (!menuEnabled.includes(action)) return;
    if (menu || moreMenu || folderMenu || viewMenu || moveDialog || ruleDialog || sortMenu || filterMenu || savedMenu || ask || folderMoveDialog || newFolder || uploadDialog || categoriesDialog || followUpDialog || snoozeDialog || goToDialog) return;
    if (action === "openFile") {
      void openEmlFile();
      return;
    }
    if (action === "print") {
      printCurrent();
      return;
    }
    if (action === "myDay") {
      toggleMyDay();
      return;
    }
    if (action === "new" || action === "sync") {
      void run(action, null);
      return;
    }
    if (multi) {
      void runOnSelection(action);
      return;
    }
    run(action, selected);
  }

  /** A command on a multiple selection. */
  async function runOnSelection(action: MenuAction) {
    switch (action) {
      case "openFile":
      case "print":
        return;
      case "delete":
        return bulk("delete");
      case "flag":
        return bulk("flag");
      case "moveTo":
        return bulk("move");
      case "markRead":
      case "markUnread":
        await readRows(selectedRows, action === "markRead");
        return;
    }
  }

  /** Keys come from the table in `lib/shortcuts.ts`; see "P2: keyboard shortcuts, drag and drop, context menu". */
  /**
   * Up and Down move between folders, as in the sidebar of Mail and Outlook;
   * only the open folder is in the Tab order (ux-01). Enter or Space opens it.
   */
  function folderKey(e: KeyboardEvent) {
    // A focused folder of an account whose folders are on this computer
    // (card p6-03): Shift+F10 or the Menu key opens its menu, Delete or
    // Backspace asks to delete it.
    if (account?.downloadsMail && e.target instanceof HTMLElement && e.target.matches("[data-folder]") && !e.metaKey && !e.ctrlKey && !e.altKey) {
      const m = mailboxes.find((x) => String(x.id) === (e.target as HTMLElement).dataset.folder);
      if (m && !m.local) {
        if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
          e.preventDefault();
          e.stopPropagation();
          const box = e.target.getBoundingClientRect();
          folderMenu = { x: box.left + 24, y: box.bottom, mailbox: m };
          return;
        }
        // On a folder, Delete acts on the folder, never on the selected
        // message; a standard folder cannot be deleted, so it does nothing.
        if (e.key === "Delete" || e.key === "Backspace") {
          e.preventDefault();
          e.stopPropagation();
          if (!e.shiftKey && canEditFolder(m)) void askDelete(m);
          return;
        }
      }
    }
    if (e.key === "F2" && e.target instanceof HTMLElement && e.target.matches("[data-folder]")) {
      const m = mailboxes.find((x) => String(x.id) === (e.target as HTMLElement).dataset.folder);
      if (m && canEditFolder(m)) {
        e.preventDefault();
        askRename(m);
      }
      return;
    }
    // Right and Left on a folder of an account section open and close it, or move to its
    // first subfolder or its parent, as in Outlook (card ux-69).
    if ((e.key === "ArrowRight" || e.key === "ArrowLeft") && !e.altKey && !e.metaKey && !e.ctrlKey && !e.shiftKey && e.target instanceof HTMLElement && e.target.matches("[data-folder]")) {
      const id = Number(e.target.dataset.folder);
      const owner = Number.isFinite(id) ? ownerOf(id) : null;
      const a = accounts.find((x) => x.id === owner);
      const boxes = a ? foldersOf(a.id) : [];
      const hit = !!a && e.target.closest("ul.account-folders") !== null;
      const k = hit ? treeKey(visibleRows(mailboxTree(boxes), openFolders), boxes, id, e.key) : null;
      if (k) {
        e.preventDefault();
        e.stopPropagation();
        const m = boxes.find((x) => x.id === id);
        if (k.do === "open" && m) toggleFolder(m, true, a);
        else if (k.do === "close" && m) toggleFolder(m, false, a);
        else if (k.do === "focus") document.querySelector<HTMLElement>(`#pane-folders ul.account-folders [data-folder="${k.id}"]`)?.focus();
      }
      return;
    }
    if ((e.key !== "ArrowDown" && e.key !== "ArrowUp") || e.altKey || e.metaKey || e.ctrlKey) return;
    // The account headers are stops too, so a collapsed account is reached (D50).
    const stops = "[data-folder], [data-account]";
    if (!(e.target instanceof HTMLElement) || !e.target.matches(stops)) return;
    const all = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>(stops)];
    const next = all[all.indexOf(e.target) + (e.key === "ArrowDown" ? 1 : -1)];
    e.preventDefault();
    e.stopPropagation();
    next?.focus();
  }

  /**
   * New folder from the keyboard (card p6-03): under the focused folder, at
   * the top on a focused account header, else under the open folder; only
   * for an account that can create folders (card ux-74). True when it opened.
   */
  function newFolderKey(): boolean {
    const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const header = el?.closest<HTMLElement>("[data-account]");
    if (header) {
      const a = accounts.find((x) => String(x.id) === header.dataset.account);
      if (!a || !canCreateTopLevel(a)) return false;
      void openNewFolder(a, null);
      return true;
    }
    if (!account || !accountCreatesFolders(account)) return false;
    const focused = el?.closest<HTMLElement>("[data-folder]")?.dataset.folder;
    const at = mailboxes.find((x) => String(x.id) === (focused ?? String(mailboxId)));
    const parent = at && canCreateSubfolder(account, at) ? at.id : null;
    // Another user's account has no top level to put a folder in.
    if (parent === null && !canCreateTopLevel(account)) return false;
    void openNewFolder(account, parent);
    return true;
  }

  /** F6 and Shift+F6: the next or previous region of the Mail module (ux-06). */
  function regionsKey(e: KeyboardEvent): boolean {
    const dir = regionKey(e);
    if (!dir) return false;
    // Outside Mail F6 does nothing, but it is still held back from the browser:
    // Firefox would move the focus to its address bar.
    e.preventDefault();
    if (module !== "mail") return true;
    cycleRegions(
      [
        { element: document.getElementById("pane-folders"), stop: "[data-folder][tabindex='0']", shown: !mode.flyout || foldersOpen },
        { element: document.getElementById("pane-list"), stop: ".row[tabindex='0']", shown: !(mode.single && showReader) },
        { element: document.getElementById("pane-reader"), shown: !(mode.single && !showReader) },
        { element: document.querySelector<HTMLElement>(".work > [role='toolbar']"), stop: "[tabindex='0']", shown: true },
      ],
      document.activeElement,
      dir === "back",
    );
    return true;
  }

  /** Text zoom of the reading pane and composer (card p4-22): a step up or down, or back to 100%. */
  function changeZoom(dir: 1 | -1 | 0) {
    const next = zoomStep(prefs.textZoom, dir);
    savePref(() => localStorage, "textZoom", next);
    prefs = refreshAppearance();
    toast = { text: `Text size ${next}%` };
  }

  function keydown(e: KeyboardEvent) {
    // Text zoom works everywhere in the window, the floating composer included.
    const zoom = zoomKey(e, IS_MAC);
    if (zoom !== null) {
      e.preventDefault();
      changeZoom(zoom);
      return;
    }
    // The context menu handles its own keys.
    if (menu || moreMenu || folderMenu || viewMenu || moveDialog || ruleDialog || sortMenu || filterMenu || savedMenu || ask || folderMoveDialog || newFolder || uploadDialog || categoriesDialog || followUpDialog || snoozeDialog || goToDialog) return;
    // The Settings dialog handles its own keys, Escape included.
    if (settingsDialog !== null || (e.target instanceof Element && e.target.closest(".settings-dialog"))) return;
    if (regionsKey(e)) return;
    // A floating composer panel has its own keys; mail shortcuts do not apply inside it.
    if (e.target instanceof Element && e.target.closest("[data-draft]")) return;
    // Settings: Cmd+, on macOS, the platform convention. Elsewhere Ctrl+, is
    // Outlook's previous message (card ux-23), so Settings has no key there.
    if (IS_MAC && e.key === "," && e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) {
      e.preventDefault();
      openSettings();
      return;
    }
    const action = shortcutFor(e, IS_MAC);
    // Module switching, as Outlook's Ctrl+1, Ctrl+2 and Ctrl+3.
    const modules: Partial<Record<ShortcutAction, Module>> = { goMail: "mail", goCalendar: "calendar", goContacts: "contacts" };
    const target = action ? modules[action] : undefined;
    if (target && !composing) {
      e.preventDefault();
      module = target;
      return;
    }
    if (action === "search") {
      e.preventDefault();
      searchBox?.focus();
      return;
    }
    // Files in and out (card p4-20). On the desktop the menu bar takes these
    // keys first; in a browser they would print the page or open a file in the tab.
    if (action === "openFile" && !composing) {
      e.preventDefault();
      void openEmlFile();
      return;
    }
    if (action === "print") {
      e.preventDefault();
      if (!composing) printCurrent();
      return;
    }
    if (e.key === "Escape" && pimOpen && document.activeElement === searchBox) {
      pimOpen = false;
      if (module !== "mail") {
        query = "";
        pimInput();
        searchBox?.blur();
        return;
      }
    }
    if (e.key === "Escape" && updatePop) {
      updatePop = false;
      return;
    }
    // A peek (cards ux-118, ux-128): Escape closes it; Tab from its button
    // goes into it.
    if (peek && e.key === "Escape") {
      e.preventDefault();
      closePeek(document.activeElement === peekButton(peek.from));
      return;
    }
    if (peek && e.key === "Tab" && !e.shiftKey && document.activeElement === peekButton(peek.from)) {
      const into = document.querySelector<HTMLElement>('[data-peek] [data-agenda-row][tabindex="0"], [data-peek] button');
      if (into) {
        e.preventDefault();
        into.focus();
        return;
      }
    }
    // Esc stops a running sync after the account it is at.
    if (e.key === "Escape" && syncing) syncStop = true;
    // Cmd/Ctrl+Z undoes the last calendar change too (card ux-114); the notice is shared with Mail.
    if (module === "calendar" && action === "undo" && !composing && !typing(e.target)) {
      e.preventDefault();
      undoLast();
      return;
    }
    // ⌘N (Ctrl+N) in Contacts: New contact, the module's first New item (card ux-120). Calendar handles its own.
    if (module === "contacts" && action === "new" && !composing && !typing(e.target)) {
      e.preventDefault();
      if (!e.repeat && newReason("contact", newCan) === null) newItem("contact");
      return;
    }
    // The Calendar module handles its own keys.
    if (module !== "mail") return;
    if (e.key === "Escape" && !typing(e.target)) {
      if (multi) {
        selection = { ids: [], anchor: null };
        return;
      }
      if (mode.single && viewing && !composing) {
        back();
        return;
      }
    }
    if (e.key === "Escape" && document.activeElement === searchBox && searched !== null) {
      backFromSearch();
      return;
    }
    if (action === "myDay") {
      e.preventDefault();
      if (!e.repeat) toggleMyDay();
      return;
    }
    if (e.key === "Escape" && myDayOverlay && !(e.target instanceof Element && e.target.closest(".myday, .popover"))) {
      myDayOverlayOpen = false;
      return;
    }
    if (action === "newFolder" && !composing && !typing(e.target)) {
      if (newFolderKey()) e.preventDefault();
      return;
    }
    if (action === null || composing || typing(e.target) || !bridge) return;
    // The macOS keys of card ux-22 work only with the focus in the folders,
    // the message list or the reading pane (⌘T is the font panel in the composer).
    if (IS_MAC && MAC_PANE_ACTIONS.has(action) && !paneFocus()) return;
    // Holding a key must not delete or flag one message after another.
    if (e.repeat && ["delete", "deletePermanently", "flag", "new", "reply", "replyAll", "forward", "undo", "markAllRead", ...FOLLOW_KEYS.keys()].includes(action)) {
      e.preventDefault();
      return;
    }
    if (listKey(e, action)) return;
    if (multi && ["delete", "markRead", "markUnread", "flag"].includes(action)) {
      e.preventDefault();
      const canDelete = currentMailbox?.role !== "trash" && currentMailbox?.role !== "drafts";
      if (action === "delete") {
        if (canDelete) void bulk("delete");
      } else void bulk(action === "flag" ? "flag" : "read");
      return;
    }
    // A button handles Enter and Space itself; the table has no such keys here.
    if (run(action, selected)) e.preventDefault();
  }

  /**
   * The keys of the Outlook keyboard batch (cards ux-16, ux-17, ux-23) that
   * are not message actions of `run`. True when the key was used.
   */
  function listKey(e: KeyboardEvent, action: ShortcutAction): boolean {
    switch (action) {
      case "selectAll": {
        // Only with the focus in the message list; elsewhere it selects text.
        if (!(document.activeElement instanceof Element && document.activeElement.closest("#pane-list"))) return false;
        e.preventDefault();
        const next = selectAllRows(emails.map((r) => r.id), selection, selected?.id ?? null);
        if (next) {
          selection = next;
          composing = null;
          clearTimeout(readTimer);
        }
        return true;
      }
      case "extendDown":
      case "extendUp":
      case "extendPageDown":
      case "extendPageUp":
      case "extendToEnd":
      case "extendToStart": {
        // Shift+Home, End, Page Up and Page Down (card ux-109) only in the list; elsewhere they select text.
        const far = action !== "extendDown" && action !== "extendUp";
        if (far && !listHasFocus()) return false;
        e.preventDefault();
        const dir = action === "extendDown" || action === "extendPageDown" || action === "extendToEnd" ? 1 : -1;
        const steps = action === "extendToEnd" || action === "extendToStart" ? Infinity : far ? (list?.pageRows() ?? 1) : 1;
        const next = extendSelection(emails.map((r) => r.id), selection, selected?.id ?? null, dir, steps);
        if (!next) return true;
        if (next.selection.ids.length === 1) {
          // Back to one row: that row is open, as after a Shift-click on it.
          const only = emails.find((r) => r.id === next.selection.ids[0]);
          selection = { ids: [], anchor: next.selection.anchor };
          if (only && only.id !== selected?.id) void open(only, viewing);
        } else {
          selection = next.selection;
          composing = null;
          clearTimeout(readTimer);
        }
        list?.reveal(next.lead);
        document.getElementById(`row-${next.lead}`)?.focus({ preventScroll: true });
        return true;
      }
      case "undo":
        e.preventDefault();
        undoLast();
        return true;
      case "goInbox": {
        e.preventDefault();
        const inbox = mailboxes.find((m) => m.role === "inbox");
        if (inbox) void selectMailbox(inbox.id);
        return true;
      }
      case "markAllRead": {
        // The open folder, after asking, as the Mark all as read of the folder menu does.
        if (!currentMailbox || searched !== null || currentMailbox.readOnly || (currentMailbox.unread ?? 0) === 0) return false;
        e.preventDefault();
        askMarkFolderRead(currentMailbox);
        return true;
      }
      case "followToday":
      case "followTomorrow":
      case "followThisWeek":
      case "followNextWeek":
      case "followNoDate":
      case "followComplete": {
        const rows = multi ? selectedRows : selected ? [selected] : [];
        if (rows.length === 0 || currentMailbox?.readOnly) return false;
        e.preventDefault();
        void changeFollowUp(rows, { kind: FOLLOW_KEYS.get(action)! });
        return true;
      }
      case "followReminder": {
        const rows = multi ? selectedRows : selected ? [selected] : [];
        if (rows.length === 0 || currentMailbox?.readOnly) return false;
        e.preventDefault();
        followReminder = true;
        followUpDialog = rows;
        return true;
      }
      case "goToFolder":
        e.preventDefault();
        if (account) goToDialog = true;
        return true;
      case "followUp": {
        const rows = multi ? selectedRows : selected ? [selected] : [];
        if (rows.length === 0) return false;
        e.preventDefault();
        followUpDialog = rows;
        return true;
      }
      case "deletePermanently": {
        // One message at a time, with the confirmation of Deleted Items.
        const row = selected;
        if (multi || !row) return false;
        e.preventDefault();
        void confirmPermanentDelete(row);
        return true;
      }
    }
    return false;
  }

  /** Shift+Delete (card ux-23): the reading pane's "Delete permanently?" for the message. */
  async function confirmPermanentDelete(row: EmailRow) {
    if (selected?.id !== row.id) await open(row);
    confirmDestroy = true;
  }

  // ---- files in and out (card p4-20) --------------------------------------------

  async function openEmlFile() {
    if (!bridge) return;
    try {
      const file = await bridge.openEmlFile();
      if (file) showEml(file);
    } catch (e) {
      toast = { text: errorText(e) };
    }
  }

  function showEml(file: EmlFile) {
    if (eml && bridge) void bridge.closeEml(eml.token).catch(() => undefined);
    eml = file;
  }

  /** Something is dragged over the window, or a message file was dropped on it. */
  function fileDropped(e: FileDropEvent) {
    if (e.type === "over") dropOver = !composing;
    else if (e.type === "leave") dropOver = false;
    else if (e.type === "opened") {
      dropOver = false;
      // A message file dropped while composing is attached to the draft (card ux-92).
      if (!composing) showEml(e.file);
    } else {
      dropOver = false;
      // A picture dropped on the composer is the composer's (card ux-30).
      if (!composing) toast = { text: e.message };
    }
  }

  /** Prints what the open module shows: the selected message, or the calendar view. */
  function printCurrent() {
    if (module === "calendar") calendarPrint += 1;
    else if (module === "mail") void printSelected();
  }

  async function printSelected() {
    const b = bridge;
    const m = message;
    if (!b || !m || !selected || composing) return;
    try {
      await printDocument(
        b,
        messagePrintDocument({
          subject: m.subject,
          from: m.from,
          to: m.to,
          cc: m.cc,
          date: readingDate(m.date ?? selected.receivedAt),
          attachments: listedAttachments(m.attachments, false).map((a) => a.name),
          html: m.html,
          text: m.text,
        }),
      );
    } catch (e) {
      toast = { text: errorText(e) };
    }
  }

  async function saveAsEml(row: EmailRow) {
    if (!bridge) return;
    try {
      const name = await bridge.saveEml(row.id);
      if (name) toast = { text: `Saved ${name}.` };
    } catch (e) {
      toast = { text: errorText(e) };
    }
  }

  /** A message in a window of its own; on the web the reading pane is the viewer. */
  function openInWindow(row: EmailRow) {
    if (!bridge) return;
    if (bridge.hasMessageWindow) {
      void bridge.openMessageWindow(row.id).catch((e: unknown) => (toast = { text: errorText(e) }));
    } else {
      document.getElementById("pane-reader")?.focus();
    }
  }

  /** Dragging with the Option or Alt key held takes the message, or the selected messages, out as files. */
  function dragOut(row: EmailRow) {
    if (!bridge) return;
    const rows = multi && selectedRows.some((r) => r.id === row.id) ? selectedRows : [row];
    void bridge.dragMessages(rows.map((r) => r.id)).catch((e: unknown) => (toast = { text: errorText(e) }));
  }

  async function exportFolder(m: Mailbox) {
    if (!bridge) return;
    try {
      await bridge.exportMailbox(m.id);
    } catch (e) {
      toast = { text: errorText(e) };
    }
  }

  function exportProgress(p: import("./bridge").ExportProgress) {
    const folder = mailboxes.find((m) => m.id === p.mailboxId)?.name ?? "the folder";
    const text = exportProgressText(p, folder);
    if (p.state === "running") {
      toast = { text, undo: () => void bridge?.cancelExport(), actionLabel: "Cancel", seconds: 3600 };
    } else {
      toast = { text };
    }
  }

  // ---- context menu and drag and drop -----------------------------------------

  /**
   * The row menu. On a row of a multiple selection it acts on the whole
   * selection; on any other row the selection becomes that row first, as in
   * Outlook.
   */
  function openMenu(row: EmailRow, x: number, y: number) {
    const inSelection = multi && selection.ids.includes(row.id);
    if (multi && !inSelection) {
      selection = { ids: [], anchor: row.id };
      void open(row);
    }
    // The menu's folders, rules and junk act on the row's account (D50).
    if (!inSelection) actOn(row);
    menu = { row, x, y, moving: false, bulk: inSelection };
  }

  /** The messages a drag that began on `row` carries. */
  function dragRows(row: EmailRow): EmailRow[] {
    return multi && selection.ids.includes(row.id) ? selectedRows : [row];
  }

  /**
   * A press on a row: a drag onto a folder follows if the pointer moves
   * sideways (`lib/rowDrag.ts`); a mostly vertical move hands over to the
   * list's press-and-drag selection (`vertical`, card ux-109).
   */
  function rowDragPress(row: EmailRow, e: PointerEvent, vertical?: (move: PointerEvent | MouseEvent) => void) {
    trackRowDrag(e, {
      vertical,
      label: () => {
        const n = dragRows(row).length;
        return n > 1 ? `${n} messages` : (row.subject ?? "(no subject)");
      },
      begin: () => {
        draggingRows = dragRows(row);
        dragging = row;
        // A message of a unified view drops on its own account's folders (D50).
        if (accountsOf(draggingRows).length === 1) actOn(row);
      },
      over: (id) => {
        dropTarget = id !== null && accepts(id) ? id : null;
        dwellOver(id);
      },
      drop: (id) => {
        if (id !== null) dropOn(id);
      },
      end: () => {
        dwellOver(null);
        dragging = null;
        draggingRows = [];
        dropTarget = null;
      },
    });
  }

  /** Press and drag to select (card ux-109): the list reports the range; the selection changes on release. */
  function selectDrag(e: { phase: "start"; row: number; keys: DragKeys } | { phase: "move" | "end" | "cancel"; row: number }) {
    if (e.phase === "start") {
      dragSel = beginDragSelect(emails.map((r) => r.id), selection, selected?.id ?? null, e.row, e.keys);
      dragIds = dragTo(dragSel, e.row);
      return;
    }
    const s = dragSel;
    if (!s) return;
    if (e.phase === "move") {
      dragIds = dragTo(s, e.row);
      return;
    }
    dragSel = null;
    dragIds = null;
    if (e.phase === "cancel") {
      selection = cancelDragSelect(s);
      return;
    }
    const done = finishDragSelect(s, e.row);
    selection = done.selection;
    if (done.open !== null) {
      const only = emails.find((r) => r.id === done.open);
      if (only && only.id !== selected?.id) void open(only);
    } else if (done.selection.ids.length >= 2) {
      composing = null;
      clearTimeout(readTimer);
    }
    document.getElementById(`row-${e.row}`)?.focus({ preventScroll: true });
  }

  /** The folder list, under the Move to command when it is shown, otherwise beside the row. */
  function openMoveMenu(row: EmailRow, anchor: HTMLElement | null) {
    const box = (anchor ?? document.getElementById(`row-${row.id}`))?.getBoundingClientRect();
    menu = { row, x: box?.left ?? 0, y: box ? box.bottom : 0, moving: true };
  }

  function below(anchor: HTMLElement): { x: number; y: number } {
    const box = anchor.getBoundingClientRect();
    return { x: box.left, y: box.bottom };
  }

  function archiveRow(row: EmailRow) {
    const to = roleFolderOf(row, "archive");
    if (to !== null) moveRow(row, to);
    else if (listAcross) toast = { text: `${rowMark(row)?.name ?? "This account"} has no Archive folder.` };
  }

  const selectedUnread = $derived(selected !== null && (selected.unread || (selected.unreadCount ?? 0) > 0));
  const inArchive = $derived(searched === null && mailboxId !== null && mailboxId === archiveId);
  /** The open folder is the account's Snoozed folder (card ux-56). */
  const inSnoozed = $derived(searched === null && view === null && currentMailbox?.role === "snoozed" || (searched === null && view === null && currentMailbox?.parentId === null && currentMailbox?.name.toLowerCase() === "snoozed"));
  /** A folder shared to read only: nothing can be snoozed out of it. */
  const readOnlyHere = $derived(searched === null && currentMailbox?.readOnly === true);
  /** Archive is offered: the account has an Archive folder, or in a unified view any account may (D50). */
  const canArchive = $derived(listAcross || (archiveId !== null && !inArchive));

  /** The command bar; every command calls the same handler as its shortcut and the context menu. */
  const commands = $derived.by(() => {
    const none = selected === null;
    const row = selected;
    // A folder shared with the user to read only (cards p4-16, p4-17).
    const readOnly = searched === null && currentMailbox?.readOnly === true;
    const locked = (title: string) => (readOnly ? READ_ONLY_FOLDER : title);
    const t = (label: string, action: ShortcutAction) => `${label} (${hint(action)})`;
    const primary: Command = { id: "new", label: "New message", icon: "compose", title: t("New message", "new"), run: () => void newMessage(), menu: newMenuFor("mail") };
    const syncCommand: Command = {
      id: "sync",
      label: syncing ? "Syncing…" : "Sync",
      icon: "sync",
      title: syncing ? "Syncing every account… Press Esc to stop" : `Sync (${hint("sync")}): check every account now`,
      hint: hint("sync"),
      pressed: syncing,
      busy: syncing,
      run: () => void syncNow(),
    };
    const groups: Command[][] = [
      [
        { id: "delete", label: "Delete", icon: "trash", title: locked(t("Delete", "delete")), hint: hint("delete"), disabled: none || readOnly, run: () => row && void deleteRow(row) },
        {
          id: "archive",
          label: "Archive",
          icon: "archive",
          title: locked(archiveId === null ? "Archive (this account has no Archive folder)" : "Archive"),
          disabled: none || (!acrossAccounts && (archiveId === null || inArchive)) || readOnly,
          run: () => row && archiveRow(row),
        },
        {
          id: "move",
          label: "Move to",
          icon: "move",
          title: acrossAccounts ? MOVE_ONE_ACCOUNT : locked(t("Move to", "moveTo")),
          hint: hint("moveTo"),
          disabled: none || readOnly || acrossAccounts,
          run: (a) => row && openMoveMenu(row, a),
        },
      ],
      [
        { id: "reply", label: "Reply", icon: "reply", title: t("Reply", "reply"), hint: hint("reply"), disabled: none || acrossAccounts, run: () => reply("reply") },
        { id: "replyAll", label: "Reply all", icon: "replyAll", title: t("Reply all", "replyAll"), hint: hint("replyAll"), disabled: none || acrossAccounts, run: () => reply("replyAll") },
        { id: "forward", label: "Forward", icon: "forward", title: t("Forward", "forward"), hint: hint("forward"), disabled: none || acrossAccounts, run: () => reply("forward") },
      ],
      [
        {
          id: "read",
          label: selectedUnread ? "Read" : "Unread",
          icon: selectedUnread ? "read" : "unread",
          title: locked(selectedUnread ? t("Mark as read", "markRead") : t("Mark as unread", "markUnread")),
          hint: hint(selectedUnread ? "markRead" : "markUnread"),
          disabled: none || (readOnly && !(currentMailbox?.rights ?? []).includes("maySetSeen")),
          run: () => row && void readRows([row], selectedUnread),
        },
        {
          id: "flag",
          label: "Flag",
          icon: "flag",
          title: locked(flagHint(row?.flagged ?? false) ? `${row?.flagged ? "Clear flag" : "Flag"} (${flagHint(row?.flagged ?? false)})` : "Clear flag"),
          hint: flagHint(row?.flagged ?? false),
          disabled: none || readOnly,
          pressed: row?.flagged ?? false,
          run: () => row && void flagRows([row], !row.flagged),
        },
        {
          id: "snooze",
          label: "Snooze",
          icon: "clock",
          title: locked("Snooze: hide the message until a time you choose"),
          disabled: none || readOnly,
          run: (anchor) => row && openSubMenu(row, anchor, "snooze"),
        },
        {
          id: "pin",
          label: row?.pinned ? "Unpin" : "Pin",
          icon: "pin",
          title: locked(row?.pinned ? "Unpin" : "Pin to the top of the folder"),
          disabled: none || readOnly,
          pressed: row?.pinned ?? false,
          run: () => row && void pinRows([row], !row.pinned),
        },
      ],
      [
        {
          id: "rules",
          label: "Rules",
          icon: "rules",
          title: row ? "Create a rule from this message" : "Rules",
          disabled: !rulesState?.supported || acrossAccounts,
          run: () => (row ? (ruleDialog = row) : openMailSettings("rules")),
        },
        {
          id: "autoReplies",
          label: "Automatic replies",
          icon: "clock",
          title: "Automatic replies",
          disabled: !autoReplies?.supported,
          pressed: autoReplies?.enabled ?? false,
          run: () => openMailSettings("auto-replies"),
        },
      ],
    ];
    const trailing: Command[] = [
      {
        id: "myDay",
        label: "My Day",
        icon: "today",
        title: `My Day (${IS_MAC ? "⇧⌘Y" : "Ctrl+Shift+Y"})`,
        pressed: myDayDocked || myDayOverlay,
        keep: true,
        peek: { enter: () => peekEnter("button"), leave: () => peekLeave("button"), open: () => openPeek("button") },
        run: () => toggleMyDay(),
      },
      { id: "more", label: "More", icon: "more", title: "More commands", run: (a, hidden) => (moreMenu = { ...below(a), anchor: a, hidden: hidden ?? [] }) },
    ];
    return { primary, sync: syncCommand, groups, trailing };
  });

  /** Sign out of the browser sign-in; or sign in again once the tokens are gone. */
  function oauthItem(choose: (work: () => void) => () => void): MenuItem {
    void syncError; // a refused renewal shows up as a sync error; rebuild the menu then
    const oauth = bridge!.oauth!;
    return oauth.signedIn()
      ? { label: "Sign out", onselect: choose(() => void signOut()) }
      : { label: "Sign in again…", onselect: choose(() => void act(() => oauth.signIn())) };
  }

  async function signOut() {
    const b = bridge;
    if (!b?.oauth) return;
    if (outbox.length > 0) {
      actionError = "Messages are waiting to be sent. Wait until they are sent, then sign out.";
      return;
    }
    await act(async () => {
      await b.oauth!.signOut();
      // Nothing from the account stays in the page: start again from the sign-in screen.
      window.location.assign("/");
    });
  }

  const moreItems = $derived.by((): MenuItem[] => {
    const choose = (work: () => void) => () => {
      moreMenu = null;
      work();
    };
    return [
      { label: syncing ? "Syncing…" : "Sync", hint: hint("sync"), disabled: syncing, onselect: choose(() => void syncNow()) },
      { label: "Open message file…", hint: hint("openFile"), onselect: choose(() => void openEmlFile()) },
      // Reached from here on macOS, where Outlook has no key for it (card ux-42, D88).
      ...(module === "mail" && account
        ? [{ label: "Go to folder…", hint: hint("goToFolder"), onselect: choose(() => (goToDialog = true)) }]
        : []),
      ...(module === "mail" && selected && message && !composing && !multi
        ? [{ label: "Print message…", hint: hint("print"), onselect: choose(printCurrent) }]
        : []),
      ...(module === "mail" && currentMailbox && searched === null
        ? [{ label: `Export ${currentMailbox.name} as .mbox…`, onselect: choose(() => void exportFolder(currentMailbox!)) }]
        : []),
      // PST import is desktop only; the web client's Settings leave the page out.
      ...(bridge?.settings.hiddenPages.includes("import")
        ? []
        : [{ label: "Import data files…", onselect: choose(() => openSettings("import")) }]),
      { label: "Report a problem…", onselect: choose(() => openReportProblem()) },
      ...(bridge?.oauth?.hasAccount() ? [oauthItem(choose)] : []),
      { label: "Settings…", hint: IS_MAC ? "⌘," : "Ctrl+,", onselect: choose(() => openSettings()) },
    ];
  });

  /** The hidden commands of the bar first (card ux-67), then More's own items; Sync is not listed twice. */
  function moreMenuItems(open: NonNullable<typeof moreMenu>): MenuItem[] {
    const listed = overflowItems(open.hidden, open.anchor, () => (moreMenu = null));
    const own = open.hidden.some((c) => c.id === "sync") ? moreItems.slice(1) : moreItems;
    return withOverflow(listed, own);
  }

  function closeMenu() {
    const row = menu?.row;
    menu = null;
    // Focus goes back to the row the menu was opened on, so the keyboard continues from there.
    if (row) void tick().then(() => document.getElementById(`row-${row.id}`)?.focus());
  }

  const hint = (action: ShortcutAction) => shortcutLabel(action, IS_MAC);
  /**
   * The key shown for Flag. On macOS it is Ctrl+5 (flag with no date, as in
   * Outlook for Mac), which never clears a flag, so a flagged message's Clear
   * flag shows none; elsewhere Insert toggles (card ux-22).
   */
  const flagHint = (flagged: boolean) => (IS_MAC ? (flagged ? "" : hint("followNoDate")) : hint("flag"));
  /** The key of a follow-up choice, for the Follow up list. */
  const followHint = (target: FollowUpTarget | "custom"): string => {
    if (target === "custom") return hint("followUp");
    const action = {
      today: "followToday",
      tomorrow: "followTomorrow",
      thisWeek: "followThisWeek",
      nextWeek: "followNextWeek",
      noDate: "followNoDate",
      complete: "followComplete",
    }[target.kind as string] as ShortcutAction | undefined;
    return action ? hint(action) : "";
  };

  /** Runs a menu choice: the menu closes first. */
  const chooseMenu = (work: () => void) => () => {
    closeMenu();
    work();
  };

  /** The Categorize list for these rows (card p4-23); a submenu of the row menu, or alone under a button. */
  function categorizeItems(row: EmailRow): MenuItem[] {
    const rows = menuRows(row);
    const has = (name: string) => rows.every((r) => (r.categories ?? []).some((c) => keyOf(c) === keyOf(name)));
    // The master list, then the categories found on the messages that are not in it.
    const onRows = shownAll([...categoryList.map((c) => c.name), ...rows.flatMap((r) => r.categories ?? [])], categoryList);
    return [
      ...onRows.map((c) => ({
        label: c.name,
        checked: has(c.name),
        dot: categoryStyle(c.colour),
        onselect: chooseMenu(() => void changeCategory(rows, c.name, !has(c.name))),
      })),
      {
        label: "All categories…",
        separator: onRows.length > 0,
        onselect: chooseMenu(() => (categoriesDialog = true)),
      },
    ];
  }

  /** The Snooze list for these rows (card ux-56). */
  function snoozeItems(row: EmailRow): MenuItem[] {
    const rows = menuRows(row);
    const now = new Date();
    return snoozeChoices(now).map((c): MenuItem => {
      const at = c.at;
      return {
        label: c.label,
        ...(at === null ? {} : { hint: choiceHint(at, now) }),
        separator: at === null,
        onselect: chooseMenu(() => (at === null ? (snoozeDialog = rows) : void snoozeRows(rows, at))),
      };
    });
  }

  /** The Follow up list for these rows (cards p4-23 and ux-22). */
  function followUpItems(row: EmailRow): MenuItem[] {
    const rows = menuRows(row);
    return FOLLOW_UP_CHOICES.flatMap((c, i): MenuItem[] => {
      if (c === null) return [];
      const separator = FOLLOW_UP_CHOICES[i - 1] === null;
      const target = c.target;
      return [
        {
          label: c.label,
          separator,
          ...(followHint(target) ? { hint: followHint(target) } : {}),
          onselect: chooseMenu(() => (target === "custom" ? (followUpDialog = rows) : void changeFollowUp(rows, target))),
        },
        // Outlook for Mac's Ctrl+= (card ux-22): the same box with the reminder on.
        ...(IS_MAC && target === "custom"
          ? [{ label: "Add reminder…", hint: hint("followReminder"), onselect: chooseMenu(() => { followReminder = true; followUpDialog = rows; }) }]
          : []),
      ];
    });
  }

  /** The folders a message or the selection can be moved to, as a list. */
  function moveItems(row: EmailRow, isBulk: boolean): MenuItem[] {
    const here = searched === null ? mailboxId : null;
    return [
      ...tree.map((node) => ({
        label: node.mailbox.name,
        depth: node.depth,
        disabled: node.mailbox.id === here,
        onselect: chooseMenu(() => (isBulk ? void bulk("move", null, node.mailbox.id) : void moveRow(row, node.mailbox.id))),
      })),
      ...(isBulk ? [] : [{ label: "Search all folders…", hint: hint("moveTo"), onselect: chooseMenu(() => (moveDialog = row)) }]),
    ];
  }

  const menuItems = $derived.by((): MenuItem[] => {
    if (!menu) return [];
    const row = menu.row;
    // From a button of the reading pane or the command bar one list opens alone, below the button.
    if (menu.sub === "categorize") return categorizeItems(row);
    if (menu.sub === "snooze") return snoozeItems(row);
    if (menu.sub === "followup") return followUpItems(row);
    if (menu.moving) return moveItems(row, menu.bulk === true);
    const sub = {
      followUp: followUpItems(row),
      move: moveItems(row, menu.bulk === true),
      categorize: categorizeItems(row),
      snooze: snoozeItems(row),
    };
    if (menu.bulk) {
      // A multiple selection: what makes sense for several messages at once.
      const rows = selectedRows;
      const allFlagged = rows.every((r) => r.flagged);
      const allMuted = rows.every((r) => r.muted);
      const allPinned = rows.every((r) => r.pinned);
      return bulkMenu({
        count: rows.length,
        anyUnread: rows.some((r) => r.unread || (r.unreadCount ?? 0) > 0),
        allFlagged,
        allPinned,
        allMuted,
        anySnoozed: rows.some((r) => r.snoozedUntil != null) || inSnoozed,
        readOnly: readOnlyHere,
        canArchive,
        oneAccount: accountsOf(rows).length <= 1,
        canDelete: currentMailbox?.role !== "trash" && currentMailbox?.role !== "drafts",
        hint,
        flagHint: flagHint(allFlagged),
        sub,
        run: {
          read: chooseMenu(() => void bulk("read")),
          flag: chooseMenu(() => void bulk("flag")),
          pin: chooseMenu(() => void pinRows(rows, !allPinned)),
          mute: chooseMenu(async () => {
            for (const r of rows) await changeMute(r, !allMuted);
          }),
          unsnooze: chooseMenu(() => void unsnoozeRows(rows)),
          archive: chooseMenu(() => void bulk("archive")),
          remove: chooseMenu(() => void bulk("delete")),
        },
      });
    }
    const unread = row.unread || (row.unreadCount ?? 0) > 0;
    return messageMenu({
      unread,
      flagged: row.flagged,
      pinned: !!row.pinned,
      muted: !!row.muted,
      snoozed: row.snoozedUntil != null || inSnoozed,
      readOnly: readOnlyHere,
      canArchive,
      hasJunk: junkFolder !== null,
      inJunk: junkFolder !== null && searched === null && mailboxId === junkFolder.id,
      canBlock: junkFolder !== null && !!rulesState?.supported && !!row.from[0],
      canRule: !!rulesState?.supported,
      hint,
      flagHint: flagHint(row.flagged),
      sub,
      run: {
        reply: chooseMenu(() => reply("reply", row)),
        replyAll: chooseMenu(() => reply("replyAll", row)),
        forward: chooseMenu(() => reply("forward", row)),
        forwardAttachment: chooseMenu(() => reply("forwardAttachment", row)),
        read: chooseMenu(() => void readRows([row], unread)),
        flag: chooseMenu(() => void flagRows([row], !row.flagged)),
        pin: chooseMenu(() => void pinRows([row], !row.pinned)),
        mute: chooseMenu(() => void changeMute(row, !row.muted)),
        unsnooze: chooseMenu(() => void unsnoozeRows([row])),
        archive: chooseMenu(() => archiveRow(row)),
        newWindow: chooseMenu(() => openInWindow(row)),
        saveEml: chooseMenu(() => void saveAsEml(row)),
        rule: chooseMenu(() => (ruleDialog = row)),
        junk: chooseMenu(() => void junkRow(row, !(junkFolder !== null && searched === null && mailboxId === junkFolder.id))),
        block: chooseMenu(() => void blockRow(row)),
        remove: chooseMenu(() => void deleteRow(row)),
      },
    });
  });

  const folderMenuItems = $derived.by((): MenuItem[] => {
    if (!folderMenu) return [];
    const m = folderMenu.mailbox;
    const pinned = account ? isFavourite(favouriteList, { account: account.id, folder: m.id }) : false;
    const choose = (work: () => void) => () => {
      folderMenu = null;
      work();
    };
    const acc = account;
    // The keys and hints of folders on this computer stay with POP accounts (card p6-03).
    const here = !!acc?.downloadsMail && !m.local;
    return buildFolderMenu({
      pinned,
      // Every folder with subfolders, at any depth (card ux-124).
      subtree: mailboxes.some((x) => x.parentId === m.id)
        ? { expand: subtreeWouldChange(openFolders, mailboxes, m.id, true), collapse: subtreeWouldChange(openFolders, mailboxes, m.id, false) }
        : null,
      // Folders the user makes (cards p6-03 and ux-74).
      canNew: !!acc && canCreateSubfolder(acc, m),
      canEdit: canEditFolder(m),
      canShare: !!m.canShare,
      shareLabel: shareMenuLabel("folder"),
      canCopy: !!acc && !!bridge?.copyFolders && canCopyFolder(accounts, acc) && !(m.local && m.parentId === null),
      canEmpty: canEmpty(m),
      canUpload: !!m.local && m.parentId !== null && (m.total ?? 0) > 0,
      keys: here,
      newHint: shortcutLabel("newFolder", IS_MAC),
      deleteHint: here ? (IS_MAC ? "⌫" : "Delete") : undefined,
      run: {
        markRead: choose(() => void markAllRead(m)),
        favourite: choose(() => toggleFolderFavourite(m.id)),
        expandAll: choose(() => acc && setFolderSubtree(acc, m.id, true)),
        collapseAll: choose(() => acc && setFolderSubtree(acc, m.id, false)),
        newFolder: choose(() => acc && void openNewFolder(acc, m.id)),
        rename: choose(() => askRename(m)),
        move: choose(() => (folderMoveDialog = m)),
        share: choose(() => openShare("folder", m.id, m.name)),
        copy: choose(() => acc && openCopy(m, acc.id, null, null)),
        exportMbox: choose(() => void exportFolder(m)),
        upload: choose(() => (uploadDialog = m)),
        empty: choose(() => askEmpty(m)),
        remove: choose(() => void askDelete(m)),
      },
    });
  });

  // ---- folder and list housekeeping (card p4-19) --------------------------------

  /** Runs the open question's work; a failure keeps the dialog open with the reason. */
  async function answerAsk(value: string) {
    const current = ask;
    if (!current) return;
    ask = { ...current, busy: true, error: null };
    try {
      await current.run(value);
      ask = null;
    } catch (e) {
      ask = { ...current, busy: false, error: errorText(e) };
    }
  }

  /** Marks the open folder read after asking (Option+Cmd+T on macOS, card ux-22); queued like the folder menu's. */
  function askMarkFolderRead(m: Mailbox) {
    const n = m.unread ?? 0;
    ask = {
      title: "Mark all as read",
      text: `Mark ${n === 1 ? "the unread message" : `all ${n} unread messages`} in ${m.name} as read?`,
      action: "Mark as read",
      run: async () => {
        await bridge!.markMailboxRead(m.id);
        releaseFolder(heldRows, m.id);
        await refresh();
      },
    };
  }

  async function markAllRead(m: Mailbox) {
    await act(async () => {
      await bridge!.markMailboxRead(m.id);
      releaseFolder(heldRows, m.id);
      await refresh();
    });
  }

  function askRename(m: Mailbox) {
    ask = {
      title: "Rename folder",
      field: { label: "Folder name", value: m.name },
      action: "Rename",
      run: async (name) => {
        if (account?.downloadsMail && mailboxes.some((x) => x.id === m.id) && name.includes("/")) {
          throw new Error(POP_FOLDER_SLASH);
        }
        await bridge!.renameMailbox(m.id, name);
        await refresh();
      },
    };
  }

  async function askDelete(m: Mailbox) {
    if (!bridge) return;
    const b = bridge;
    let how: "deletedItems" | "permanently";
    try {
      how = await b.folderDeletion(m.id);
    } catch (e) {
      actionError = errorText(e);
      return;
    }
    const run = async () => {
      await b.deleteMailbox(m.id);
      await refresh();
    };
    // An account whose folders are on this computer (card p6-03, D74): the
    // approved wording, and the rules that file into the folder.
    if (account?.downloadsMail && !m.local) {
      const tree = subtree(mailboxes, m.id);
      const messages = mailboxes.filter((x) => tree.has(x.id)).reduce((sum, x) => sum + (x.total ?? 0), 0);
      if (how === "deletedItems") {
        let rules: RulesState | null = null;
        try {
          rules = await b.getRules(account.id);
        } catch {
          // Without the rules the dialog only lacks the notice.
        }
        const path = folderPath(mailboxes, m.id, rules?.folderSeparator ?? "/");
        ask = {
          ...popDeleteQuestion(m.name, m.total ?? 0),
          notice: path === null ? null : rulesNotice(rulesInto(rules, path, rules?.folderSeparator ?? "/")),
          focusCancel: true,
          run,
        };
      } else {
        const inside = mailboxes.filter((x) => tree.has(x.id) && x.id !== m.id).map((x) => x.name);
        ask = { ...popForeverQuestion(m.name, messages, inside, !!account.leavesOnServer), danger: true, run };
      }
      return;
    }
    const q = deletionQuestion(m.name, how);
    ask = {
      ...q,
      danger: how === "permanently",
      run,
    };
  }

  function askEmpty(m: Mailbox) {
    const tree = subtree(mailboxes, m.id);
    const q = account?.downloadsMail
      ? popEmptyQuestion(
          m.name,
          mailboxes.filter((x) => tree.has(x.id)).reduce((sum, x) => sum + (x.total ?? 0), 0),
          tree.size - 1,
          !!account.leavesOnServer,
        )
      : emptyQuestion(m, tree.size - 1);
    ask = {
      ...q,
      danger: true,
      run: async () => {
        await bridge!.emptyMailbox(m.id);
        await refresh();
      },
    };
  }

  async function moveFolder(m: Mailbox, parent: number | null) {
    await act(async () => {
      await bridge!.moveMailbox(m.id, parent);
      await refresh();
    });
  }

  function setSort(next: ListSort) {
    listSort = next;
    saveListSort(() => localStorage, next);
    if (view !== null) void selectView(view, true, viewOnly);
    else if (mailboxId !== null) void selectMailbox(mailboxId, true);
  }

  /** Chooses the read-state filter (card ux-20, D57) and reads the list again from its start. */
  function setReadFilter(next: ReadFilter) {
    filterMenu = null;
    if (next === readFilter) return;
    readFilter = next;
    if (view !== null) void selectView(view, true, viewOnly);
    else if (mailboxId !== null) void selectMailbox(mailboxId, true);
  }

  const filterItems = $derived.by((): MenuItem[] =>
    READ_FILTERS.filter((f) => view !== "unread" || (f.value !== "unread" && f.value !== "read")).map((f) => ({ label: f.label, checked: f.value === readFilter, radio: true, onselect: () => setReadFilter(f.value) })),
  );

  /** The filter shows for lists of a folder or view, not in the Unread view (it is moot there) or for search results (which have their own Unread toggle). */
  const canFilter = $derived(searched === null && (view !== "unread" || viewOnly !== null) && (view !== null || mailboxId !== null));

  const sortItems = $derived.by((): MenuItem[] => {
    const choose = (next: ListSort) => () => {
      sortMenu = null;
      setSort(next);
    };
    return [
      ...SORT_CHOICES.map((c) => ({
        label: c.key === listSort.key ? `✓ ${c.label}` : c.label,
        onselect: choose(chooseSort(listSort, c.key)),
      })),
      { label: `Reverse: ${directionLabel({ ...listSort, descending: !listSort.descending })}`, onselect: choose({ ...listSort, descending: !listSort.descending }) },
    ];
  });

  const sortLabel = $derived(SORT_CHOICES.find((c) => c.key === listSort.key)?.label ?? "Date");

  /** Runs a saved search as typed: its text, its filters and its date choice worked out for today. */
  function runSaved(s: SavedSearch) {
    clearSearch();
    query = s.text;
    datePreset = s.date;
    const dates = s.date === "custom" || s.date === "any" ? {} : dateRange(s.date, new Date());
    filters = { ...s.filters, ...dates };
    filtersOpen = true;
    activeSaved = s.id;
    scopeChoice = s.scope ?? "account";
    void search(s.text);
  }

  /** Opens an account at its Inbox, for a row of another account's search (D56). */
  async function openAccountAtInbox(a: Account) {
    await openAccount(a, foldersOf(a.id).find((m) => m.role === "inbox")?.id ?? null);
  }

  /** A row of Search folders: the account's search runs on that account. */
  async function openSaved(a: Account, s: SavedSearch) {
    if (s.id === UNREAD_MAIL.id) {
      // A view of the account's unread mail, not a search (card ux-28, D87); the rows say their account.
      await selectView("unread", false, a.id);
      return;
    }
    if (a.id !== account?.id) {
      await openAccountAtInbox(a);
      savedSearches = loadSavedSearches(() => localStorage, a.id);
    }
    runSaved(s);
  }

  function storeSaved(list: SavedSearch[]) {
    savedSearches = list;
    if (account) saveSavedSearches(() => localStorage, account.id, list);
  }

  function askSaveSearch() {
    if (searched === null) return;
    const text = searched;
    // Current folder is kept as This account with the Folder filter (D68).
    const savedScope = scope === "all" ? "all" : "account";
    const kept = scope === "folder" && view === null ? { ...filters, mailboxId } : filters;
    const date = datePreset;
    ask = {
      title: "Save search",
      text: "The search is shown under Search folders and runs again when you choose it.",
      field: { label: "Name", value: text },
      action: "Save",
      run: async (name) => {
        const problem = nameProblem(name, savedSearches);
        if (problem) throw new Error(problem);
        const made = savedSearch(`s-${Date.now().toString(36)}`, name, text, kept, date, savedScope);
        storeSaved([...savedSearches, made]);
        activeSaved = made.id;
      },
    };
  }

  const viewMenuItems = $derived.by((): MenuItem[] => {
    if (!viewMenu) return [];
    const name = viewMenu.name;
    return [
      {
        label: isFavourite(favouriteList, { view: name }) ? "Remove from Favourites" : "Add to Favourites",
        onselect: () => {
          viewMenu = null;
          toggleFavouriteEntry({ view: name });
        },
      },
    ];
  });

  const savedMenuItems = $derived.by((): MenuItem[] => {
    if (!savedMenu) return [];
    const s = savedMenu.search;
    const choose = (work: () => void) => () => {
      savedMenu = null;
      work();
    };
    if (s.id === UNREAD_MAIL.id) {
      const of = savedMenu.of;
      return groupItems(
        [{ label: "Open", onselect: choose(() => void openSaved(of, s)) }],
        [{ label: "Mark all as read", onselect: choose(() => askMarkUnreadMailRead(of)) }],
      );
    }
    if (s.id === "flagged") return [{ label: "Open", onselect: choose(() => runSaved(s)) }];
    return groupItems(
      [{ label: "Open", onselect: choose(() => runSaved(s)) }],
      [{
        label: "Rename…",
        onselect: choose(() => {
          ask = {
            title: "Rename search",
            field: { label: "Name", value: s.name },
            action: "Rename",
            run: async (name) => {
              const problem = nameProblem(name, savedSearches, s.id);
              if (problem) throw new Error(problem);
              storeSaved(savedSearches.map((x) => (x.id === s.id ? { ...x, name: name.trim() } : x)));
            },
          };
        }),
      }],
      [{
        label: "Remove",
        danger: true,
        onselect: choose(() => {
          storeSaved(savedSearches.filter((x) => x.id !== s.id));
          if (activeSaved === s.id) activeSaved = null;
        }),
      }],
    );
  });

  const junkFolder = $derived(mailboxes.find((m) => m.role === "junk") ?? null);

  /** Junk or Not junk: the message leaves the list it is shown in. */
  async function junkRow(row: EmailRow, junk: boolean) {
    const from = rowFolder(row);
    if (!(await removed(row, (b) => b.markJunk(row.id, from, junk)))) return;
    toast = { text: junk ? "Moved to Junk" : "Moved to the Inbox" };
  }

  /** Blocks the sender and moves the message to Junk; the message moves even when blocking is refused. */
  async function blockRow(row: EmailRow) {
    const sender = row.from[0]?.email;
    if (!bridge || !account || !sender) return;
    try {
      await bridge.blockSender(account.id, sender);
      await loadRules();
    } catch (e) {
      actionError = errorText(e);
    }
    await junkRow(row, true);
    if (actionError === null) toast = { text: `Blocked ${sender}. Their mail goes to Junk.` };
  }

  /** A folder accepts the dragged message unless it is the folder the message is shown in, and a dragged folder where it may go. */
  function accepts(id: number): boolean {
    const target = mailboxes.find((m) => m.id === id);
    if (target?.readOnly) return false;
    // A folder whose rights are known and do not include adding mail. A placeholder
    // folder (created offline) accepts: the move waits for its creation.
    if (draggingFolder === null && target?.rights && !target.rights.includes("mayAddItems")) return false;
    // Folders on this computer and on the server are never mixed (card ux-41).
    if (draggingFolder !== null)
      return !!target?.local === !!draggingFolder.local && canDropFolder(mailboxes, draggingFolder, id);
    // Mail from a folder on this computer goes to the server by upload; mail
    // from the server never into a folder on this computer.
    if (target?.local && !currentMailbox?.local) return false;
    if (target?.local && target.parentId === null) return false;
    // Mail moves only within its own account (D50): the folders shown as
    // drop targets are the open account's.
    if (draggingRows.some((r) => r.accountId !== undefined && r.accountId !== account?.id)) return false;
    return dragging !== null && !(searched === null && id === mailboxId);
  }

  function dropOn(id: number) {
    const row = dragging;
    const rows = draggingRows;
    const moved = draggingFolder;
    const ok = accepts(id);
    dragging = null;
    draggingRows = [];
    draggingFolder = null;
    dropTarget = null;
    if (moved && ok) void moveFolder(moved, id);
    else if (row && ok && currentMailbox?.local && !mailboxes.find((m) => m.id === id)?.local) {
      void uploadRows(rows.length > 0 ? rows : [row], id);
    } else if (row && ok) {
      if (rows.length > 1) void bulk("move", null, id, rows);
      else moveRow(row, id);
    }
  }

  // ---- mail on this computer (card ux-41, D51, slices 4 and 5) -------------------

  /** Local mail of the open account, for the notice of duplicates. */
  let localStatus = $state<LocalMailStatus | null>(null);
  /** The local folder the Upload to server dialog is open for. */
  let uploadDialog = $state<Mailbox | null>(null);

  $effect(() => {
    const id = account?.id;
    const local = currentMailbox?.local === true;
    localStatus = null;
    if (!bridge || id === undefined || !local) return;
    void bridge
      .localMailStatus(id)
      .then((s) => {
        if (account?.id === id) localStatus = s;
      })
      .catch(() => undefined);
  });

  /** Local messages dropped on a server folder start an upload; their local copies go once uploaded. */
  async function uploadRows(rows: EmailRow[], target: number) {
    if (!bridge || !account) return;
    const b = bridge;
    const owner = account.id;
    const name = mailboxes.find((m) => m.id === target)?.name ?? "the folder";
    await act(async () => {
      await b.uploadLocalEmails(owner, rows.map((r) => r.id), target, false);
      toast = { text: `Uploading ${rows.length === 1 ? "1 message" : `${rows.length} messages`} to ${name}. Progress is in Settings, Import data files.` };
    });
  }

  async function startUpload(m: Mailbox, target: number, keepCopy: boolean) {
    if (!bridge || !account) return;
    const b = bridge;
    const owner = account.id;
    uploadDialog = null;
    await act(async () => {
      await b.uploadLocalFolder(owner, m.id, target, keepCopy);
      toast = { text: `Uploading ${m.name} to the server. Progress is in Settings, Import data files.` };
    });
  }

  // ---- copying a folder to another account (card ux-61, D66) -------------------

  function openCopy(m: Mailbox, source: number, target: number | null, parent: number | null) {
    copyDialog = { folder: m, source, account: target, parent, error: null, busy: false };
  }

  /** Starts the copy job; a refusal stays in the dialog. Progress is in Settings, Import data files. */
  async function startCopy(target: number, parent: number | null, subfolders: boolean) {
    const current = copyDialog;
    if (!bridge || !current) return;
    copyDialog = { ...current, busy: true, error: null };
    try {
      await bridge.copyFolderToAccount(current.folder.id, subfolders, target, parent);
      copyDialog = null;
      const to = accounts.find((a) => a.id === target)?.name ?? "the account";
      toast = { text: `Copying ${current.folder.name} to ${to}. Progress is in Settings, Import data files.` };
    } catch (e) {
      if (copyDialog?.folder === current.folder) copyDialog = { ...current, busy: false, error: errorText(e) };
    }
  }

  function askRemoveDuplicates(count: number) {
    if (!bridge || !account) return;
    const b = bridge;
    const owner = account.id;
    ask = {
      title: "Remove local copies?",
      text: `${count === 1 ? "1 message" : `${count.toLocaleString("en-US")} messages`} on this computer ${count === 1 ? "is" : "are"} also on the server with the same Message-ID and size. Their copies on this computer are deleted for good; the server's stay.`,
      action: "Remove local copies",
      danger: true,
      run: async () => {
        const removed = await b.removeLocalDuplicates(owner);
        await refresh();
        localStatus = await b.localMailStatus(owner).catch(() => null);
        toast = { text: `${removed === 1 ? "1 local copy" : `${removed} local copies`} removed.` };
      },
    };
  }
</script>

{#snippet peekPane(from: PeekFrom, w: number)}
  {#if bridge}
    <MyDayPane
      {bridge}
      accounts={everyAccount}
      overlay
      width={w}
      version={calendarVersion}
      peek={from}
      keyboard={peek?.keyboard ?? false}
      {offline}
      {lastSync}
      onclose={() => closePeek(true)}
      onopenevent={showCalendarEvent}
      onopenday={showCalendarDay}
      onopencalendar={() => {
        closePeek(false);
        module = "calendar";
      }}
      onsettings={() => {
        closePeek(false);
        openSettings("accounts");
      }}
      onpin={pinMyDay}
      onhold={holdPeek}
      onenter={() => peekEnter(from)}
      onleave={() => peekLeave(from)}
    />
  {/if}
{/snippet}


{#snippet viewRow(name: UnifiedName, pinned: boolean)}
  {@const v = UNIFIED_VIEWS.find((x) => x.name === name)}
  {#if v}
    {@const n = name === "inboxes" ? viewCounts.inboxes : name === "unread" ? viewCounts.unread : 0}
    <button
      data-folder
      data-view={name}
      data-pinned={pinned ? "" : undefined}
      tabindex={view === name && viewOnly === null ? 0 : -1}
      class:active={view === name && viewOnly === null && searched === null}
      style:padding-left="0.8rem"
      onclick={() => void selectView(name)}
      oncontextmenu={(e) => {
        e.preventDefault();
        viewMenu = { x: e.clientX, y: e.clientY, name };
      }}
      onkeydown={(e) => {
        if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
          e.preventDefault();
          const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
          viewMenu = { x: box.left + 24, y: box.bottom, name };
        }
      }}
      ><span class="label"><Icon name={v.icon} size={14} /><span class="name">{v.label}</span></span
      >{#if n > 0}<span class="count" class:plain={name === "unread"}>{n}</span>{/if}</button
    >
  {/if}
{/snippet}

{#snippet folder(m: Mailbox, depth: number, owner: Account | null = account, tag = false, row: TreeRow | null = null)}
  {@const mine = owner !== null && owner.id === account?.id}
  {@const closedSum = row !== null && row.hasChildren && !row.open && owner !== null ? combinedUnread(foldersOf(owner.id), m.id) : 0}
  {@const mark = tag && markRows && owner !== null}
  <button
    data-folder={m.id}
    class:marked={mark}
    style={mark && owner ? accountColourStyle(accounts, owner.id) : undefined}
    title={folderTitle(m, owner, mark)}
    tabindex={m.id === mailboxId ? 0 : -1}
    class:active={m.id === mailboxId}
    class:drop={dropTarget === m.id}
    style:padding-left="{0.8 + depth * 0.9}rem"
    aria-expanded={row?.hasChildren ? row.open : undefined}
    ondblclick={() => row?.hasChildren && owner && toggleFolder(m, !row.open, owner)}
    onpointerdown={(e) => mine && (canEditFolder(m) || (!!bridge?.copyFolders && canCopyFolder(accounts, owner))) && folderPress(m, e)}
    onclick={() => (owner && !mine ? selectFolder(owner, m.id) : selectMailbox(m.id))}
    oncontextmenu={async (e) => {
      e.preventDefault();
      const at = { x: e.clientX, y: e.clientY };
      // A folder of another account: its actions act on that account, so it opens first (D50).
      if (owner && !mine) await selectFolder(owner, m.id);
      folderMenu = { ...at, mailbox: m };
    }}
  >
    <span class="label"
      >{#if row}<TreeTwisty hasChildren={row.hasChildren} open={row.open} ontoggle={() => owner && toggleFolder(m, !row.open, owner)} />{/if}{#if m.local && m.parentId === null}<span class="computer" data-on-computer><Icon name="computer" size={14} /></span>{:else}<RoleIcon role={m.role} />{/if}<span class="name">{m.name}</span
      >{#if mark && owner}<span class="of-account" data-of-account>{owner.name}</span>{/if}{#if m.readOnly}<span class="lock" title="Read only" aria-label="Read only"><Icon name="lock" size={12} /></span>{/if}</span
    >
    {#if m.local && m.parentId === null}
      {@const n = mailboxes.filter((x) => x.local).reduce((sum, x) => sum + (x.total ?? 0), 0)}
      {#if n > 0}<span class="count plain" title="Messages on this computer">{n}</span>{/if}
    {:else if closedSum > 0}
      <span class="count" title={closedSum > (m.unread ?? 0) ? `${closedSum - (m.unread ?? 0)} unread in subfolders` : undefined}>{closedSum}</span>
    {:else if m.unread}
      <span class="count">{m.unread}</span>
    {/if}
  </button>
{/snippet}

<svelte:window
  bind:innerWidth={windowWidth}
  onkeydown={keydown}
  onpointerdowncapture={pressOutside}
  onblur={() => setTimeout(frameFocus, 0)}
  ononline={connectivity}
  onfocus={() => void updateSchedule?.nudge()}
  onoffline={connectivity}
/>

{#if startError}
  <p role="alert" class="fatal">Could not reach the core: {startError}</p>
{:else if !bridge}
  <p class="fatal">Starting…</p>
{:else if everyAccount.length === 0}
  <div class="onboarding">
    <div class="drag" data-tauri-drag-region></div>
    <AddAccount {bridge} onadded={added} notice={signInError} />
  </div>
{:else}
  <div class="app">
    <header class="titlebar" data-tauri-drag-region>
      <div class="search">
        <Icon name="search" />
        <input
          bind:this={searchBox}
          bind:value={query}
          oninput={queryInput}
          onfocus={() => (pimOpen = query.trim() !== "")}
          onclick={() => (pimOpen = query.trim() !== "")}
          onblur={closePimPanel}
          type="search"
          placeholder={module === "mail" ? "Search mail, calendar and contacts" : module === "calendar" ? "Search calendar, contacts and mail" : "Search contacts, calendar and mail"}
          aria-label="Search mail, calendar and contacts"
        />
        <kbd aria-hidden="true">{IS_MAC ? "⌘E" : "Ctrl+E"}</kbd>
        {#if pimOpen && query.trim() !== "" && (module !== "mail" || anyHits(pimResults))}
          <SearchPim
            results={pimResults}
            text={query.trim()}
            scope={module === "calendar" || module === "contacts" ? module : "mail"}
            searching={pimSearching}
            onevent={pimShowEvent}
            oncontact={pimShowContact}
            onmail={pimSearchMail}
          />
        {/if}
      </div>
      <div class="title-actions">
        {#if appVersion !== null && /^\d/.test(appVersion)}
          <button class="ver" title="NoMailer {appVersion} · About NoMailer" onclick={() => openSettings("about")}>v{appVersion}</button>
        {/if}
        {#if updateOffer && !updateLater}
          {#if updateInstalling !== null}
            <span class="upd busy" role="status" title="Downloading version {updateOffer.version}"><Icon name="import" size={12} />{updatePercent(updateInstalling)}</span>
          {:else}
            <button class="upd" class:on={updatePop} aria-expanded={updatePop} aria-haspopup="dialog" title="Version {updateOffer.version} is available" onclick={() => (updatePop = !updatePop)}
              ><Icon name="import" size={12} />Update to {updateOffer.version}</button
            >
          {/if}
        {/if}
      </div>
    </header>

    {#if updatePop && updateOffer}
      <button class="scrim-clear" aria-label="Close" tabindex="-1" onclick={() => (updatePop = false)}></button>
      <div class="uppop" role="dialog" aria-label="Update available">
        <h4>NoMailer {updateOffer.version} is available</h4>
        <p>You have {appVersion}. NoMailer restarts when the update is installed.</p>
        {#if updateOffer.notes}<pre class="notes">{updateOffer.notes}</pre>{/if}
        <div class="acts">
          <button onclick={() => { updateLater = true; updatePop = false; }}>Later</button>
          <button class="primary" onclick={() => void installUpdate()}>Install and restart</button>
        </div>
      </div>
    {/if}

    <ModuleRail
      current={module}
      unread={allUnread}
      accounts={railAccounts}
      onaccount={(id) => void railAccount(id)}
      onaccountmenu={(id, x, y) => (accountMenu = { id, x, y })}
      onreorder={(ids) => void reorderAccounts(ids)}
      onpeekenter={() => peekEnter("rail")}
      onpeekleave={() => peekLeave("rail")}
      onpeekopen={() => openPeek("rail")}
      {filter}
      onselect={railModule}
      onsettings={() => openSettings()}
      settingsTitle="Settings ({IS_MAC ? "⌘," : "Ctrl+,"})"
    />
    <div class="work" bind:clientWidth={workWidth}>
      {#if module === "mail"}
        <CommandBar label="Mail commands" primary={commands.primary} sync={commands.sync} groups={commands.groups} trailing={commands.trailing} />
        <div
          class="shell"
          class:resizing={resizing !== null}
          data-layout={layout}
          data-flyout={mode.flyout}
          bind:clientWidth={shellWidth}
          style:--folders-w="{shownWidths.folders}px"
          style:--list-w="{listShown}px"
          data-myday={myDayDocked ? "dock" : undefined}
          style:grid-template-columns={shellColumns}
        >
          {#if mode.flyout && foldersOpen}
            <button class="scrim" aria-label="Close the folder list" tabindex="-1" onclick={() => (foldersOpen = false)}></button>
          {/if}
          <nav class="folders" data-reorder-group="panes" class:open={foldersOpen} id="pane-folders" aria-label="Mailboxes">
            <!-- svelte-ignore a11y_no_static_element_interactions (arrow keys move between the folder buttons inside) -->
            <div
              class="tree"
              onkeydown={folderKey}
              oncontextmenu={(e) => {
                // The blank space of the pane (card ux-42, D88); rows and headers have menus of their own.
                if ((e.target as HTMLElement).closest("button, a, [data-folder], .account")) return;
                if (ownAccounts(accounts).length < 2 && hiddenAccounts(accounts).length === 0) return;
                e.preventDefault();
                paneMenu = { x: e.clientX, y: e.clientY, hidden: false };
              }}
            >
              {#if account}
                <div class="favourites">
                  <!-- Card ux-113: the how-to is behind a [?]; always there while the list is empty, else on hover or focus. -->
                  <div class="fav-head" class:empty={favouriteRows.length === 0}>
                    <button
                      class="section"
                      aria-expanded={favouritesOpen}
                      onclick={() => (favouritesOpen = !favouritesOpen)}
                      ><Icon name={favouritesOpen ? "chevronDown" : "chevronRight"} size={12} /><span>Favourites</span></button
                    >
                    <span class="fav-q"><HelpTip label="About Favourites" text={FAVOURITES_HELP} /></span>
                  </div>
                  {#if favouritesOpen}
                    <span id="favourites-help" class="fav-desc">{FAVOURITES_HELP}</span>
                    <ul aria-label="Favourites" aria-describedby={favouriteRows.length === 0 ? "favourites-help" : undefined}>
                      {#each favouriteRows as f ("view" in f ? `v:${f.view}` : `${f.account.id}:${f.folder.id}`)}
                        <li>
                          {#if "view" in f}
                            {@render viewRow(f.view, true)}
                          {:else}
                            {@render folder(f.folder, 0, f.account, true)}
                          {/if}
                        </li>
                      {/each}
                    </ul>
                  {/if}
                </div>
                {#if showUnified && filter === null}
                  <div class="favourites">
                    <button
                      class="section"
                      aria-expanded={unifiedOpen}
                      onclick={() => (unifiedOpen = !unifiedOpen)}
                      oncontextmenu={(e) => {
                        e.preventDefault();
                        paneMenu = { x: e.clientX, y: e.clientY, hidden: false };
                      }}
                      ><Icon name={unifiedOpen ? "chevronDown" : "chevronRight"} size={12} /><span>All accounts</span></button
                    >
                    {#if unifiedOpen}
                      <ul aria-label="All accounts">
                        {#each UNIFIED_VIEWS as v (v.name)}
                          <li>{@render viewRow(v.name, false)}</li>
                        {/each}
                      </ul>
                    {/if}
                  </div>
                {/if}
                {#if searchRows.length > 0}
                <div class="favourites">
                  <button
                    class="section"
                    aria-expanded={searchesOpen}
                    onclick={() => (searchesOpen = !searchesOpen)}
                    ><Icon name={searchesOpen ? "chevronDown" : "chevronRight"} size={12} /><span>Search folders</span></button
                  >
                  {#if searchesOpen}
                    <ul aria-label="Search folders">
                      {#each searchRows as r (`${r.account.id}:${r.search.id}`)}
                        {@const s = r.search}
                        {@const mark = markRows}
                        <li>
                          <button
                            data-folder
                            data-search={s.id}
                            data-account-of={r.account.id}
                            tabindex="-1"
                            class="search-folder"
                            class:marked={mark}
                            class:active={s.id === UNREAD_MAIL.id
                              ? view === "unread" && viewOnly === r.account.id && searched === null
                              : activeSaved === s.id && r.account.id === account?.id && searched !== null}
                            style:padding-left="0.8rem"
                            style={mark ? accountColourStyle(accounts, r.account.id) : undefined}
                            title={mark ? `${r.account.name} · ${r.account.username}` : undefined}
                            onclick={() => void openSaved(r.account, s)}
                            oncontextmenu={async (e) => {
                              e.preventDefault();
                              const at = { x: e.clientX, y: e.clientY };
                              // Its actions act on its own account, so it opens first (D56).
                              if (r.account.id !== account?.id && s.id !== UNREAD_MAIL.id) await openAccountAtInbox(r.account);
                              savedMenu = { ...at, search: s, of: r.account };
                            }}
                            ><span class="label"><Icon name={s.id === "flagged" ? "flag" : s.id === UNREAD_MAIL.id ? "unread" : "search"} size={14} /><span class="name">{s.name}</span
                              >{#if mark}<span class="of-account" data-of-account>{r.account.name}</span>{/if}</span
                            >{#if s.id === UNREAD_MAIL.id}
                              {@const n = unifiedCounts(unreadFolders, [r.account.id]).unread}
                              {#if n > 0}<span class="count plain" data-unread-mail-count>{n}</span>{/if}
                            {/if}</button
                          >
                        </li>
                      {/each}
                    </ul>
                  {/if}
                </div>
                {/if}
              {/if}
              {#each paneAccounts(accounts, filter) as a (a.id)}
                {@const current = a.id === account?.id}
                {@const collapsed = isCollapsed(sections, a)}
                {@const boxes = foldersOf(a.id)}
                {@const unreadHere = boxes.find((m) => m.role === "inbox")?.unread ?? 0}
                {@const colour = accountColourStyle(accounts, a.id)}
                {@const q = quotas[a.id]}
                {@const ring = q && quotaLineOn[a.id] !== false ? q : null}
                <div class="account-row" class:linked={isLinked(a)} class:coloured={colour !== ""} class:has-ring={ring !== null}>
                  <button
                    class="account"
                    class:linked={isLinked(a)}
                    class:current
                    class:coloured={colour !== ""}
                    class:drop={(current && dropTarget === -1) || dropCopyAccount === a.id}
                    class:dragging={draggingAccount === a.id}
                    class:drop-before={draggingAccount !== null && dropAccountBefore === a.id}
                    style={colour}
                    data-account={a.id}
                    aria-expanded={!collapsed}
                    aria-label={accountHeadLabel(a.name, a.username)}
                    data-reorder={isLinked(a) ? undefined : a.id}
                    onpointerdown={(e) => accountPress(e, a)}
                    onclick={() => void openAccountHeader(a)}
                    oncontextmenu={(e) => {
                      e.preventDefault();
                      accountMenu = { id: a.id, x: e.clientX, y: e.clientY };
                    }}
                    onkeydown={(e) => {
                      if (e.key === "ArrowRight" && collapsed) toggleSection(a, false);
                      else if (e.key === "ArrowLeft" && !collapsed) toggleSection(a, true);
                      else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
                        const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
                        accountMenu = { id: a.id, x: box.left + 24, y: box.bottom };
                      } else return;
                      e.preventDefault();
                    }}
                    ><span class="twisty-slot" aria-hidden="true"></span><AccountTitle
                      name={a.name}
                      address={a.username}
                    />{#if isLinked(a)}<span class="shared-pill">Shared</span>{/if}{#if collapsed && unreadHere > 0}<span
                        class="count"
                        aria-label="{unreadHere} unread in the Inbox">{unreadHere}</span
                      >{/if}</button
                  >
                  <AccountTwisty open={!collapsed} account={a.id} ontoggle={() => toggleSection(a)} />
                  {#if ring}
                    <QuotaRing quota={ring} size={fileSize} account={a.id} onopen={() => openSettings(detailsPage(a.id))} />
                  {/if}
                </div>
                {#if !collapsed}
                  <ul class="account-folders" aria-label={a.name}>
                    {#each visibleRows(mailboxTree(boxes), openFolders) as node (node.mailbox.id)}
                      <li>{@render folder(node.mailbox, node.depth, a, false, node)}</li>
                    {/each}
                  </ul>
                {/if}
              {/each}
            </div>
            <FailedChanges count={unsaved.length} onshow={showUnsaved} />
            <Outbox
              items={outbox}
              account={(id) => {
                const name = ownerName(id);
                return name === null ? null : { name, style: accountColourStyle(accounts, id) };
              }}
              onopen={openDraft}
              onretry={(id) => void act(async () => { await bridge!.retryDraft(id); await refreshOutbox(); })}
              {offline}
              onedit={(id) => void act(async () => { await bridge!.reopenDraft(id); openDraft(id); })}
              oncancel={(id) => void cancelSend(id)}
              onunschedule={(id, edit) => void unschedule(id, edit)}
              onreport={(item) => {
                const owner = accounts.find((a) => a.id === item.accountId);
                openReportProblem(owner ? notSentChoice(owner) : null);
              }}
              ondiscard={(id) => void act(async () => { await bridge!.discardDraft(id); await refreshOutbox(); })}
            />
            {#if actionError}
              <p role="alert" class="error pane-note">{actionError}</p>
            {/if}
          </nav>

          <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (a focusable separator is the ARIA window splitter pattern) -->
          {#if !mode.flyout}
          <div
            class="splitter"
            style:left="var(--folders-w)"
            role="separator"
            tabindex="0"
            aria-label="Resize the folder pane"
            aria-controls="pane-folders"
            aria-orientation="vertical"
            aria-valuenow={shownWidths.folders}
            aria-valuemin={PANE_LIMITS.folders.min}
            aria-valuemax={maxWidth("folders", shownWidths, shellWidth)}
            title="Drag to resize; double-click to reset"
            onpointerdown={(e) => resizeStart(e, "folders")}
            onpointermove={resizeMove}
            onpointerup={resizeEnd}
            onpointercancel={resizeEnd}
            onlostpointercapture={resizeEnd}
            ondblclick={() => resizeReset("folders")}
            onkeydown={(e) => resizeKey(e, "folders")}
          ></div>
          {/if}
          <section class="list" class:hidden={mode.single && showReader} id="pane-list" aria-label="Messages">
            {#if listMulti}
              <div class="list-head selecting">
                <h1>{(dragIds ?? selection.ids).length} selected</h1>
                <button class="link" onclick={() => (selection = { ids: emails.map((e) => e.id), anchor: selection.anchor })}>Select all</button>
                <button class="quiet icon-only" title="Clear selection (Esc)" aria-label="Clear selection" onclick={() => (selection = { ids: [], anchor: null })}><Icon name="close" /></button>
              </div>
            {:else}
              <div class="list-head">
                {#if mode.flyout}
                  <button class="quiet icon-only" title="Folders" aria-label="Show folders" aria-expanded={foldersOpen} aria-controls="pane-folders" onclick={() => (foldersOpen = !foldersOpen)}><Icon name="sidebar" /></button>
                {/if}
                <div class="lt">
                  <h1 title={listTitle}>{listTitle}</h1>
                  {#if searched !== null}
                    <span class="list-account">{emails.length} {emails.length === 1 ? "result" : "results"}{#if listAcross}
                        · <span data-search-accounts>{new Set(searchTargets.map((t) => t.accountId)).size} accounts</span>{/if}</span>
                  {:else if view !== null}
                    {@const only = viewOnly === null ? null : accounts.find((a) => a.id === viewOnly)}
                    {#if only}
                      <span class="list-account" title={only.name}>{only.name}</span>
                    {:else}
                      <span class="list-account" title="{included.length} accounts">{included.length} accounts</span>
                    {/if}
                  {:else if account}
                    <span class="list-account" title={account.name}>{account.name}</span>
                  {/if}
                </div>
                {#if canFilter}
                  <button
                    class="quiet sort filter"
                    class:active={readFilter !== "all"}
                    aria-haspopup="menu"
                    aria-expanded={filterMenu !== null}
                    aria-label={filterAccessibleName(readFilter)}
                    title="Filter messages: {readFilter === 'all' ? 'all messages' : filterButtonLabel(readFilter).toLowerCase()}"
                    onclick={(e) => {
                      const r = e.currentTarget.getBoundingClientRect();
                      filterMenu = { x: r.left, y: r.bottom + 4 };
                    }}><Icon name="filter" size={13} />{filterButtonLabel(readFilter)}</button
                  >
                {/if}
                {#if searched === null}
                  <button
                    class="quiet sort"
                    class:active={listSort.key !== DEFAULT_SORT.key || listSort.descending !== DEFAULT_SORT.descending}
                    aria-haspopup="menu"
                    aria-expanded={sortMenu !== null}
                    title="Sort by {sortLabel}, {directionLabel(listSort)}"
                    onclick={(e) => {
                      const r = e.currentTarget.getBoundingClientRect();
                      sortMenu = { x: r.left, y: r.bottom + 4 };
                    }}><Icon name="sortv" size={13} />By {sortLabel} <span aria-hidden="true">{listSort.descending ? "↓" : "↑"}</span></button
                  >
                {/if}
                {#if searched !== null}
                  {#if activeSaved === null && !(scope === "folder" && view !== null)}<button class="link save-search" onclick={askSaveSearch}>Save search</button>{/if}
                  <button
                    class="icon-button"
                    aria-label="Search filters"
                    aria-pressed={filtersOpen}
                    title="Search filters"
                    onclick={() => (filtersOpen = !filtersOpen)}><Icon name="filter" /></button
                  >
                {/if}
              </div>
            {/if}
            {#if offline}
              <p class="offline" role="status">
                <Icon name="offline" />
                <span>You're offline. You can read, write and file mail; changes are sent when you reconnect.{outbox.length > 0 ? ` ${outbox.length} waiting in the Outbox.` : ""}</span>
              </p>
            {/if}
            <UnsavedNotice items={unsaved} onretry={retryUnsaved} ondiscard={discardUnsaved} />
            {#if searched !== null}
              <div hidden={!filtersOpen}>
                {#key filterEpoch}
                  <SearchFilterRow
                    {filters}
                    {mailboxes}
                    {datePreset}
                    categories={categoryList}
                    onchange={filtersChanged}
                    onpreset={(p) => (datePreset = p)}
                    {scope}
                    scopes={scopeOptions}
                    onscope={scopeChanged}
                    folderFilter={folderFilterShown(scope)}
                  />
                {/key}
              </div>
            {/if}
            {#if searched !== null}
              <p class="muted note">
                {searchingServer
                  ? "Searching the server…"
                  : searched === ""
                    ? "Messages on this computer that match the filters"
                    : `Results for “${searched}”${scopePhrase(scope, currentMailbox?.name ?? null, filters.mailboxId != null, view)}`}
                <button class="link" onclick={backFromSearch}>Clear</button>
              </p>
              {#if searchCoverage}
                <p class="muted note search-coverage" data-search-coverage><Icon name="info" size={14} />{searchCoverage}</p>
              {/if}
              {#if searchNote}
                <p class="muted note">{searchNote}</p>
              {/if}
            {/if}
            {#if currentMailbox?.local && searched === null && (localStatus?.duplicates ?? 0) > 0}
              {@const dupes = localStatus?.duplicates ?? 0}
              <p class="muted note" data-local-duplicates>
                {dupes === 1 ? "1 message is" : dupes.toLocaleString("en-US") + " messages are"} on this computer and also on the server.
                <button class="link" onclick={() => askRemoveDuplicates(dupes)}>Remove local copies…</button>
              </p>
            {/if}
            {#if canFilter && readFilter !== "all" && !bridge?.backfillOnScroll && currentMailbox && !folderComplete(currentMailbox)}
              <p class="muted note">{incompleteNote(readFilter)}</p>
            {/if}
            {#if emails.length === 0}
              {#if listLoading || syncing || searchingServer}
                <SkeletonRows {rowHeight} avatars={prefs.senderImages} />
              {:else if progressRow && currentMailbox}
                <BackfillRow stored={currentMailbox.backfill?.stored ?? 0} total={currentMailbox.total} {offline} {rowHeight} />
              {:else if canFilter && emptyFiltered(readFilter)}
                {@const none = emptyFiltered(readFilter)}
                {#if none}
                  <EmptyState icon="read" title={none.title} text={none.text}>
                    <button onclick={() => setReadFilter("all")}>Show all</button>
                  </EmptyState>
                {/if}
              {:else}
                {@const empty = view !== null && searched === null ? emptyView(view, viewOnly !== null) : emptyList(currentMailbox, searched)}
                <EmptyState icon={empty.icon} title={empty.title} text={empty.text} />
              {/if}
            {/if}
            {#if emails.length > 0}
              <MessageList
                bind:this={list}
                showCount={conversational}
                {rowHeight}
                senderImages={prefs.senderImages}
                photos={rowPhotos}
                highlight={highlightWords}
                dateGroups={searched !== null || groupsByDay(listSort)}
                rows={emails}
                accountOf={listAcross ? rowMark : null}
                context={{ role: currentMailbox?.role ?? null, search: searched !== null }}
                categories={categoryList}
                selectedId={selected?.id ?? null}
                selectedIds={multi ? selection.ids : []}
                {canArchive}
                onquick={quick}
                {hasMore}
                loading={loadingOlder}
                resetKey={searched !== null ? `search:${searched}` : view !== null ? `view:${view}` : mailboxId}
                onopen={rowClick}
                onwindow={openInWindow}
                ondragout={bridge.canDragOut ? dragOut : undefined}
                onmore={() => void loadMore()}
                oncontext={openMenu}
                onrowdrag={rowDragPress}
                dragging={dragging !== null}
                liveIds={dragIds}
                onselectdrag={selectDrag}
              >
                {#snippet footer()}
                  {#if progressRow && currentMailbox}
                    <BackfillRow stored={currentMailbox.backfill?.stored ?? 0} total={currentMailbox.total} {offline} {rowHeight} />
                  {/if}
                {/snippet}
              </MessageList>
            {/if}
            {#if loadingOlder && !progressRow}
              <p class="muted note">Loading older messages…</p>
            {:else if exhaustedAt !== null && exhaustedAt === emails.length && searched === null && actionError}
              <p class="center pad"><button onclick={() => { exhaustedAt = null; }}>Try loading older messages again</button></p>
            {/if}
          </section>

          <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (a focusable separator is the ARIA window splitter pattern) -->
          {#if layout === "right" && !mode.flyout}
          <div
            class="splitter"
            style:left="calc(var(--folders-w) + var(--list-w))"
            role="separator"
            tabindex="0"
            aria-label="Resize the message list"
            aria-controls="pane-list"
            aria-orientation="vertical"
            aria-valuenow={shownWidths.list}
            aria-valuemin={PANE_LIMITS.list.min}
            aria-valuemax={maxWidth("list", shownWidths, shellWidth)}
            title="Drag to resize; double-click to reset"
            onpointerdown={(e) => resizeStart(e, "list")}
            onpointermove={resizeMove}
            onpointerup={resizeEnd}
            onpointercancel={resizeEnd}
            onlostpointercapture={resizeEnd}
            ondblclick={() => resizeReset("list")}
            onkeydown={(e) => resizeKey(e, "list")}
          ></div>
          {/if}
          <section class="pane" class:hidden={mode.single && !showReader} id="pane-reader" tabindex="-1" aria-label="Reading pane">
            {#if mode.single && !composing && showReader && !multi}
              {@const at = selected ? emails.findIndex((e) => e.id === selected?.id) : -1}
              <div class="backbar">
                <button class="quiet" onclick={back} aria-label="Back to {view !== null ? listTitle : (currentMailbox?.name ?? 'the list')}"><Icon name="chevronLeft" />{searched !== null ? "Search" : view !== null ? listTitle : (currentMailbox?.name ?? "Back")}</button>
                {#if at >= 0}
                  <span class="pos">{at + 1} of {emails.length}</span>
                  <button class="quiet icon-only" title="Previous message" aria-label="Previous message" disabled={at === 0} onclick={() => step(-1)}><Icon name="chevronLeft" /></button>
                  <button class="quiet icon-only" title="Next message" aria-label="Next message" disabled={at === emails.length - 1} onclick={() => step(1)}><Icon name="chevronRight" /></button>
                {/if}
              </div>
            {/if}
            {#if signInFailed && account}
              <SignInBanner
                accountName={account.name}
                username={account.username}
                server={account.signIn === "server"}
                onupdate={() => openSettings(passwordPage(account!.id))}
                onserversettings={changesSettings(account) ? () => openSettings(serverPage(account!.id)) : undefined}
                onreport={() => openReportProblem(signInChoice(account!))}
                oauth={account.signIn === "oauth"
                  ? {
                      bridge,
                      accountId: account.id,
                      profile: account.signInProfile,
                      ondetails: () => openSettings(passwordPage(account!.id)),
                      onsigned: () => void accountsChanged(),
                    }
                  : null}
              />
            {/if}
            {#if multi}
              <SelectionSummary
                {bridge}
                rows={selectedRows}
                shown={shownInSelection(selection)}
                accounts={selectedAccounts.map((id) => ({ name: accounts.find((a) => a.id === id)?.name ?? "", style: accountColourStyle(accounts, id) }))}
                accountStyle={listAcross ? (id) => accountColourStyle(accounts, id) : undefined}
                senderImages={prefs.senderImages}
                zoom={prefs.textZoom}
                {imagesEpoch}
                onprivacy={() => void bridge?.openSettings("privacy")}
                {canArchive}
                canDelete={currentMailbox?.role !== "trash" && currentMailbox?.role !== "drafts"}
                allUnread={selectedRows.every((r) => r.unread || (r.unreadCount ?? 0) > 0)}
                onaction={(a, anchor) => void bulk(a, anchor)}
                onclear={() => (selection = { ids: [], anchor: null })}
              />
            {:else if composing}
              {#key composing.id}
                <Composer
                  zoom={prefs.textZoom}
                  {bridge}
                  draft={composing}
                  from={fromGroups}
                  {signaturePlacement}
                  escapeCloses
                  oncontact={(accountId, name, email, contactId) =>
                    contactId === null ? addContact(accountId, name, email) : showContact(accountId, contactId)}
                  onclose={() => void composerClosed()}
                  onpopout={bridge.hasComposerWindow ? (id) => void popOut(id) : undefined}
                />
              {/key}
            {:else if selected}
              {@const row = selected}
              <Reader
                {row}
                {message}
                loading={messageLoading}
                error={messageError}
                notDownloaded={messageNotDownloaded}
                {confirmDestroy}
                senderImages={prefs.senderImages}
                zoom={prefs.textZoom}
                onmute={(muted) => void changeMute(row, muted)}
                onopenevent={(eventId, recurrenceId) => {
                  module = "calendar";
                  eventToShow = { eventId, recurrenceId, at: Date.now() };
                }}
                accountId={account?.id ?? null}
                oncompose={(to) => account && void composeTo(account.id, to)}
                oncontact={(id) => account && showContact(account.id, id)}
                onaddcontact={(name, email) => account && addContact(account.id, name, email)}
                onreply={reply}
                {bridge}
                {thread}
                {imagesEpoch}
                onopened={(t) => void changeRead(t, true)}
                onconfirm={destroySelected}
                oncancel={() => (confirmDestroy = false)}
                onattachment={(id, index, open) => attachmentAction(id, index, open)}
                onsaveall={(id, indexes) => bridge!.saveAllAttachments(id, indexes)}
                onshowimages={(choice) => void showImages(row, choice)}
                onprivacy={() => void bridge?.openSettings("privacy")}
                categories={categoryList}
                oncategorize={(anchor) => openSubMenu(row, anchor, "categorize")}
                onfollowup={(anchor) => openSubMenu(row, anchor, "followup")}
                onprint={() => void printSelected()}
                ondragattachment={bridge.canDragOut ? (id, index) => void bridge!.dragAttachment(id, index).catch((e: unknown) => (toast = { text: errorText(e) })) : undefined}
              />
            {:else}
              <div class="nothing">
                <Icon name="mail" size={36} />
                <p class="nothing-title">Select a message to read it</p>
                <p>Nothing is selected.</p>
              </div>
            {/if}
          </section>
          {#if (myDayDocked || myDayOverlay) && bridge.calendar.available}
            <MyDayPane
              {bridge}
              accounts={everyAccount}
              overlay={!myDayDocked}
              width={myDayDocked ? MYDAY_WIDTH : overlayWidth(shellWidth)}
              version={calendarVersion}
              onclose={closeMyDay}
              onopenevent={showCalendarEvent}
              onopenday={showCalendarDay}
              onopencalendar={() => {
                myDayOverlayOpen = false;
                module = "calendar";
              }}
            />
          {/if}
          {#if peek?.from === "button"}
            {@render peekPane("button", overlayWidth(shellWidth))}
          {/if}
        </div>
      {:else if module === "calendar"}
        {#if bridge.calendar.available}
          <Calendar
            {bridge}
            accounts={everyAccount}
            defaultAccountId={(accounts.find((a) => a.isDefault) ?? account)?.id ?? null}
            onaddaccount={() => openSettings("accounts")}
            onchoosecalendar={() => openSettings("calendar")}
            onaccountserver={(id) => openSettings(serverPage(id))}
            onaccountpassword={(id) => openSettings(passwordPage(id))}
            onreportproblem={(id) => openReportProblemFor(id)}
            active={module === "calendar"} onmore={(a, hidden) => (moreMenu = { ...below(a), anchor: a, hidden: hidden ?? [] })} {eventToShow} {dayToShow} prefsVersion={pimPrefsVersion} printRequest={calendarPrint} {newEventRequest} onneweventused={() => (newEventRequest = null)} newMenu={() => newMenuFor("calendar")} onnotice={(text) => (toast = { text })} onundo={offerCalendarUndo} onsync={() => syncNow()} oncompose={(id, to) => void composeTo(id, to)} {syncing} />
        {:else}
          <EmptyState icon="calendar" title="Calendar is not in the web client yet" text="Use the desktop app for your calendars for now." />
        {/if}
      {:else}
        <ContactsView
          {bridge}
          accounts={everyAccount.filter((a) => a.mail !== false || a.dav)}
          accountId={account?.id ?? null}
          onaccountserver={(id) => openSettings(serverPage(id))}
          onaccountpassword={(id) => openSettings(passwordPage(id))}
          onreportproblem={(id) => openReportProblemFor(id)}
          version={contactsVersion}
          target={contactsTarget}
          ontargetused={() => (contactsTarget = null)}
          newMenu={(own) => newMenuFor("contacts", own)}
          oncompose={(id, to) => void composeTo(id, to)}
          onopenmail={(id, row) => void showMailFromContact(id, row)}
          onopenevent={pimShowEvent}
          prefsVersion={pimPrefsVersion}
          onnotice={(text) => (toast = { text })}
          onsync={() => syncNow()}
          {syncing}
        />
      {/if}
      {#if peek?.from === "rail"}
        {@render peekPane("rail", overlayWidth(workWidth))}
      {/if}
    </div>

    <StatusBar
      {syncing}
      progress={syncProgress}
      {offline}
      error={syncError?.message ?? null}
      {lastSync}
      outbox={outbox.length}
      autoRepliesOn={autoReplies?.enabled ?? false}
      accounts={accounts.length}
      {updating}
      onupdating={() => openSettings("accounts")}
      onautoreplies={() => openMailSettings("auto-replies")}
      signIn={signInFailed && account ? account.name : null}
      unsaved={unsavedCount}
      onsignin={() => void showSignIn()}
      onunsaved={() => void showAnyUnsaved()}
      {unsavedMenu}
      onunsavedpick={(m) => void showUnsavedIn(m)}
      onunsavedclose={() => (unsavedMenu = null)}
      {rulesSorted}
      {rulesProgress}
      onrulessorted={() => { const id = rulesSorted?.accountId; rulesSorted = null; if (id !== undefined) openSettings(accountPage("rules", id)); }}
      onserversettings={syncError?.kind === "network" && account && changesSettings(account) ? () => openSettings(serverPage(account!.id)) : null}
    />
  </div>
{/if}

{#if bridge && !bridge.hasComposerWindow && dock.panels.length > 0}
  <FloatingComposers
    {bridge}
    panels={dock.panels}
    drafts={docked}
    width={windowWidth}
    {signaturePlacement}
    onminimise={(id) => (dock = dockState.minimise(dock, id))}
    onrestore={(id) => (dock = dockState.restore(dock, id, windowWidth))}
    onmaximise={(id) => (dock = dockState.toggleMaximise(dock, id, windowWidth))}
    onescape={(id) => (dock = dockState.escape(dock, id, windowWidth))}
    onsubject={(id, subject) => (dock = dockState.setSubject(dock, id, subject))}
    onfinished={(id) => void panelFinished(id)}
  />
{/if}

{#if bridge?.calendar.reminders.inPage}
  <InPageReminders {bridge} />
{/if}

{#if settingsDialog !== null}
  <SettingsApp
    embedded
    initial={settingsDialog}
    onclose={() => (settingsDialog = null)}
    onchanged={(topic) => void settingsChanged(topic)}
    onreportproblem={() => {
      settingsDialog = null;
      openReportProblem();
    }}
  />
{/if}

<PrintView />

{#if dropOver}
  <div class="drop-target" role="presentation"><p>Drop a message file to open it</p></div>
{/if}

{#if eml && bridge}
  {#key eml.token}
    <EmlViewer
      {bridge}
      file={eml}
      folders={tree.map((n) => ({ id: n.mailbox.id, name: n.mailbox.name, depth: n.depth }))}
      folderId={mailboxId}
      accountName={account?.name ?? ""}
      epoch={imagesEpoch}
      onclose={() => (eml = null)}
      onnotice={(text) => (toast = { text })}
      onimported={(id) => {
        if (id === mailboxId) void refresh();
      }}
    />
  {/key}
{/if}

{#if bridge}
  <!-- Asks before a suspicious link of a message opens (card ux-101). -->
  <LinkWarningHost {bridge} onaddress={writeToAddress} />
{/if}
{#if reportProblem && bridge}
  <ReportProblem
    {bridge}
    {accounts}
    selected={account?.id ?? null}
    signIn={signInAccounts}
    notSent={notSentAccounts}
    about={reportProblem.about}
    onclose={() => (reportProblem = null)}
    onsent={reportSent}
    onsettings={() => {
      reportProblem = null;
      openSettings("support");
    }}
  />
{/if}
{#if toast}
  {#key toast}
    <Toast text={toast.text} icon={toast.icon} action={toast.undo ? (toast.actionLabel ?? "Undo") : undefined} onaction={toast.undo} seconds={toast.seconds} onclose={() => (toast = null)} />
  {/key}
{/if}
{#if menu}
  <ContextMenu
    x={menu.x}
    y={menu.y}
    items={menuItems}
    label={menu.sub === "categorize" ? "Categorize" : menu.sub === "followup" ? "Follow up" : menu.sub === "snooze" ? "Snooze" : menu.moving ? "Move to folder" : "Message actions"}
    onclose={closeMenu}
  />
{/if}
{#if moreMenu}
  <ContextMenu x={moreMenu.x} y={moreMenu.y} items={moreMenuItems(moreMenu)} label="More commands" onclose={() => (moreMenu = null)} />
{/if}
{#if folderMenu}
  <ContextMenu x={folderMenu.x} y={folderMenu.y} items={folderMenuItems} label="Folder actions" onclose={() => (folderMenu = null)} />
{/if}
{#if shareTarget && bridge}
  <ShareDialog
    {bridge}
    kind={shareTarget.kind}
    id={shareTarget.id}
    accountId={shareTarget.accountId}
    name={shareTarget.name}
    onclose={() => (shareTarget = null)}
  />
{/if}
{#if filterMenu}
  <ContextMenu x={filterMenu.x} y={filterMenu.y} items={filterItems} label="Filter messages" onclose={() => (filterMenu = null)} />
{/if}
{#if sortMenu}
  <ContextMenu x={sortMenu.x} y={sortMenu.y} items={sortItems} label="Sort by" onclose={() => (sortMenu = null)} />
{/if}
{#if viewMenu}
  <ContextMenu x={viewMenu.x} y={viewMenu.y} items={viewMenuItems} label="View actions" onclose={() => (viewMenu = null)} />
{/if}
{#if savedMenu}
  <ContextMenu x={savedMenu.x} y={savedMenu.y} items={savedMenuItems} label="Saved search actions" onclose={() => (savedMenu = null)} />
{/if}
{#if paneMenu}
  <ContextMenu x={paneMenu.x} y={paneMenu.y} items={paneMenuItems} label={paneMenu.hidden ? "Hidden accounts" : "Folder pane actions"} onclose={() => (paneMenu = null)} />
{/if}
{#if accountMenu}
  <ContextMenu x={accountMenu.x} y={accountMenu.y} items={accountMenuItems} label="Account actions" onclose={() => (accountMenu = null)} />
{/if}
{#if ask}
  {#key ask.title}
    <AskDialog
      title={ask.title}
      text={ask.text ?? ""}
      notice={ask.notice ?? null}
      warning={ask.warning ?? null}
      focusCancel={ask.focusCancel ?? false}
      field={ask.field ?? null}
      action={ask.action}
      danger={ask.danger ?? false}
      error={ask.error ?? null}
      busy={ask.busy ?? false}
      onconfirm={(v) => void answerAsk(v)}
      oncancel={() => (ask = null)}
    />
  {/key}
{/if}
{#if newFolder}
  {@const opened = newFolder}
  {@const owner = accounts.find((a) => a.id === opened.accountId)}
  {#if owner}
    <NewFolderDialog
      accountName={owner.name}
      mailboxes={foldersOf(owner.id)}
      parentId={opened.parentId}
      local={!!owner.downloadsMail}
      oncreate={(name, parent) => createFolder(owner, name, parent)}
      oncancel={() => (newFolder = null)}
    />
  {/if}
{/if}
{#if uploadDialog}
  {@const uploading = uploadDialog}
  <UploadDialog
    folder={uploading}
    {mailboxes}
    onupload={(target, keep) => void startUpload(uploading, target, keep)}
    oncancel={() => (uploadDialog = null)}
  />
{/if}
{#if copyDialog}
  {@const copying = copyDialog}
  <CopyDialog
    folder={copying.folder}
    folders={foldersOf(copying.source)}
    sourceAccountId={copying.source}
    {accounts}
    {foldersOf}
    initialAccount={copying.account}
    initialParent={copying.parent}
    error={copying.error}
    busy={copying.busy}
    oncopy={(target, parent, sub) => void startCopy(target, parent, sub)}
    oncancel={() => (copyDialog = null)}
  />
{/if}
{#if folderMoveDialog && bridge && account}
  {@const moving = folderMoveDialog}
  <MoveDialog
    bind:openFolders
    {bridge}
    {account}
    accounts={[account]}
    {mailboxes}
    from={moving.parentId}
    subject={moving.name}
    title="Move folder"
    exclude={[...subtree(mailboxes, moving.id)]}
    topLevel={moving.parentId !== null}
    onmove={(id) => {
      folderMoveDialog = null;
      void moveFolder(moving, id);
    }}
    onmovetop={() => {
      folderMoveDialog = null;
      void moveFolder(moving, null);
    }}
    oncancel={() => (folderMoveDialog = null)}
    oncreated={(m) => (mailboxes = mailboxes.some((x) => x.id === m.id) ? mailboxes : [...mailboxes, m])}
  />
{/if}
{#if ruleDialog && bridge && account && rulesState}
  {@const row = ruleDialog}
  {@const here = searched === null ? mailboxId : null}
  <CreateRule
    {bridge}
    accountId={account.id}
    rules={rulesState}
    message={{ from: row.from, subject: row.subject, to: message && selected?.id === row.id ? message.to : [] }}
    mailboxId={here}
    folderName={here === null ? null : (mailboxes.find((m) => m.id === here)?.name ?? null)}
    folderPath={here === null ? null : rulePath(mailboxes, here)}
    onclose={(text) => {
      ruleDialog = null;
      if (text) {
        toast = { text };
        void loadRules();
        void refresh();
      }
      void tick().then(() => document.getElementById(`row-${row.id}`)?.focus());
    }}
    onallrules={() => {
      ruleDialog = null;
      openMailSettings("rules");
    }}
  />
{/if}
{#if categoriesDialog}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="backdrop" onkeydown={(e) => e.key === "Escape" && (categoriesDialog = false)}>
    <div class="dialog dlg-s categories-dialog" role="dialog" aria-modal="true" aria-labelledby="categories-title">
      <h2 id="categories-title">Categories</h2>
      <CategoryList list={categoryList} onsave={saveCategories} />
      <div class="dialog-buttons">
        <button class="primary" onclick={() => (categoriesDialog = false)}>Done</button>
      </div>
    </div>
  </div>
{/if}
{#if followUpDialog}
  {@const rows = followUpDialog}
  <FollowUpDialog
    due={rows.length === 1 ? (rows[0]?.due ?? null) : null}
    remind={followReminder}
    oncancel={() => {
      followUpDialog = null;
      followReminder = false;
    }}
    onset={(target) => {
      followUpDialog = null;
      followReminder = false;
      void changeFollowUp(rows, target);
    }}
  />
{/if}
{#if snoozeDialog}
  <SnoozeDialog
    oncancel={() => (snoozeDialog = null)}
    onset={(at) => {
      const rows = snoozeDialog ?? [];
      snoozeDialog = null;
      void snoozeRows(rows, at);
    }}
  />
{/if}
{#if goToDialog && bridge && account}
  <MoveDialog
    bind:openFolders
    {bridge}
    {account}
    {accounts}
    {mailboxes}
    from={null}
    subject=""
    title="Go to folder"
    goTo
    sets={folderSets}
    onmove={() => {}}
    ongoto={(accountId, id) => {
      goToDialog = false;
      const target = accounts.find((x) => x.id === accountId);
      if (!target) return;
      // Another account's folder opens it and clears the rail filter (D53); an account hidden from the pane gets no focus there (D88).
      void selectFolder(target, id)
        .then(() => tick())
        .then(() => (document.querySelector<HTMLElement>(`#pane-folders [data-folder="${id}"]`) ?? document.getElementById("pane-list")?.querySelector<HTMLElement>("[role=option], button.row, button"))?.focus());
    }}
    oncancel={() => (goToDialog = false)}
    oncreated={() => {}}
  />
{/if}
{#if moveDialog && bridge && account}
  {@const row = moveDialog}
  <MoveDialog
    bind:openFolders
    {bridge}
    {account}
    {accounts}
    {mailboxes}
    from={searched === null ? mailboxId : null}
    subject={row.subject ?? ""}
    onmove={(id) => {
      // `row` follows `moveDialog`, so it is read before the dialog is closed.
      const moving = row;
      moveDialog = null;
      moveRow(moving, id);
    }}
    oncancel={() => {
      const id = row.id;
      moveDialog = null;
      void tick().then(() => document.getElementById(`row-${id}`)?.focus());
    }}
    oncreated={(m) => (mailboxes = mailboxes.some((x) => x.id === m.id) ? mailboxes : [...mailboxes, m])}
  />
{/if}

<style>
  .dialog-buttons {
    display: flex;
    justify-content: flex-end;
    margin-top: var(--dlg-foot-gap);
  }
  /* ---- The shell (D28): title bar, module rail, command bar, panes, status bar ---- */
  .app {
    display: grid;
    grid-template-columns: var(--rail-w) minmax(0, 1fr);
    grid-template-rows: var(--titlebar-h) minmax(0, 1fr) var(--statusbar-h);
    height: 100vh;
    background: var(--canvas);
  }
  .app > :global(.rail) {
    grid-row: 2;
  }
  .app > :global(.status) {
    grid-column: 1 / -1;
  }
  .titlebar {
    grid-column: 1 / -1;
    display: grid;
    grid-template-columns: var(--traffic-light-inset) minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-4);
    padding: 0 var(--space-4) 0 0;
    background: var(--rail);
    border-bottom: 1px solid var(--line);
    user-select: none;
    -webkit-user-select: none;
  }
  .titlebar .search {
    grid-column: 2;
    justify-self: center;
    position: relative;
    display: flex;
    align-items: center;
    width: min(100%, 520px);
    color: var(--text-tertiary);
  }
  .titlebar .search :global(.icon) {
    position: absolute;
    left: var(--space-3);
    pointer-events: none;
  }
  .titlebar .search input {
    width: 100%;
    min-height: 28px;
    padding: 0 48px 0 30px;
    border-color: var(--line);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .titlebar .search kbd {
    position: absolute;
    right: var(--space-3);
    padding: 0 var(--space-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    pointer-events: none;
  }
  .title-actions {
    grid-column: 3;
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .ver {
    min-height: 24px;
    padding: 0 var(--space-4);
    border: 0;
    border-radius: var(--radius-full);
    background: transparent;
    box-shadow: none;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  .ver:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text-secondary);
  }
  .upd {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 24px;
    padding: 0 var(--space-4) 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-text-soft, var(--text));
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
  }
  .upd :global(.icon) {
    color: var(--accent);
  }
  .upd.on {
    box-shadow: 0 0 0 2px var(--focus, var(--accent));
  }
  .upd.busy {
    background: var(--surface-sunken);
    color: var(--text-secondary);
    box-shadow: inset 0 0 0 1px var(--line-strong);
    font-weight: normal;
  }
  .scrim-clear {
    position: fixed;
    inset: 0;
    z-index: 19;
    min-height: 0;
    border: 0;
    background: transparent;
    box-shadow: none;
    cursor: default;
  }
  .uppop {
    position: fixed;
    top: calc(var(--titlebar-h) + 4px);
    right: 10px;
    z-index: 20;
    display: grid;
    gap: var(--space-4);
    width: 320px;
    box-sizing: border-box;
    padding: var(--space-6);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    background: var(--surface-raised, var(--surface));
    box-shadow: var(--shadow-2, 0 8px 24px rgb(0 0 0 / 0.2));
    color: var(--text);
  }
  .uppop h4 {
    margin: 0;
    font-size: var(--text-base);
    font-weight: var(--weight-strong);
  }
  .uppop p {
    margin: 0;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .uppop .notes {
    max-height: 160px;
    margin: 0;
    overflow: auto;
    white-space: pre-wrap;
    font: inherit;
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .uppop .acts {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-4);
  }
  .icon-only {
    width: 28px;
    min-height: 28px;
    padding: 0;
  }
  .work {
    /* The rail's peek is placed in it, under the command bar (card ux-128). */
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    /* WebKit sizes this grid item from its content's width (the pane
       columns, measured from the shell itself) despite min-width: 0, so the
       panes overflowed the window and stopped at their content height.
       Clipping makes it a scroll container whose minimum is zero (ux-01). */
    overflow: hidden;
  }
  .shell {
    position: relative;
    flex: 1;
    display: grid;
    grid-template-columns: var(--folders-w) var(--list-w) minmax(0, 1fr);
    min-height: 0;
    background: var(--canvas);
  }
  .shell :global(.hidden),
  .hidden {
    display: none;
  }
  /* Reading pane below the list: the folder pane spans both rows. */
  .shell[data-layout="bottom"] {
    grid-template-rows: minmax(0, 1fr) minmax(0, 1fr);
  }
  .shell[data-layout="bottom"][data-flyout="false"] .folders {
    grid-row: 1 / span 2;
  }
  /* My Day docked beside a reading pane below the list: list and reader keep the column before it (card ux-118). */
  .shell[data-myday="dock"][data-layout="bottom"] .list,
  .shell[data-myday="dock"][data-layout="bottom"] .pane {
    grid-column: -3 / -2;
  }
  .shell[data-layout="bottom"] .list {
    border-right: 0;
    border-bottom: 1px solid var(--line);
  }
  /* Below 1100 px the folder pane is a flyout over the list (D28 follow-up, docs/06 "Narrow windows"). */
  .shell[data-flyout="true"] .folders {
    display: none;
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    z-index: 6;
    width: var(--folders-w);
    box-shadow: var(--shadow-2);
  }
  .shell[data-flyout="true"] .folders.open {
    display: flex;
  }
  .scrim {
    position: absolute;
    inset: 0;
    z-index: 5;
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: color-mix(in srgb, var(--text) 18%, transparent);
    box-shadow: none;
  }
  .offline {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    margin: var(--space-3) var(--space-3) 0;
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--canvas);
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .list-head.selecting {
    align-items: center;
  }
  .list-head.selecting h1 {
    flex: 1;
  }
  .backbar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }
  .backbar .pos {
    margin-left: auto;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .pane {
    display: flex;
    flex-direction: column;
  }
  /* F6 lands on the reading pane itself (ux-06). */
  .pane:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  .pane > :global(:not(.backbar, .signin-banner)) {
    flex: 1;
    min-height: 0;
  }
  .onboarding {
    min-height: 100vh;
    background: var(--canvas);
  }
  .onboarding .drag {
    height: var(--titlebar-h);
  }

  /* ---- Pane splitters: a wide hit area centred on the pane's right border ---- */
  .splitter {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 2;
    width: var(--splitter-hit);
    margin-left: calc(var(--splitter-hit) / -2);
    cursor: col-resize;
    touch-action: none;
  }
  .splitter::after {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(50% - 1px);
    width: 2px;
    background: transparent;
    transition: background-color var(--duration-fast) var(--ease);
  }
  .splitter:hover::after {
    background: var(--line-strong);
  }
  .splitter:focus-visible {
    outline: none;
  }
  .splitter:focus-visible::after,
  .splitter:active::after,
  .resizing .splitter:hover::after {
    background: var(--accent);
  }
  .resizing {
    cursor: col-resize;
    user-select: none;
  }
  /* The mail frame would otherwise take the pointer while the splitter is dragged over it. */
  .resizing :global(iframe) {
    pointer-events: none;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  /* ---- Folder pane ---- */
  .folders {
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--pane-folders);
    border-right: 1px solid var(--line);
  }
  .tree {
    flex: 1;
    overflow: auto;
    padding: var(--space-3);
  }
  /* One line per account (card ux-79, mockup mail-acct-quota): colour bar, chevron, title, then the unread count of a collapsed account and the mailbox space ring, always last. */
  .account-row {
    position: relative;
    margin-top: var(--space-2);
  }
  .account {
    justify-content: flex-start;
    gap: var(--space-2);
    width: 100%;
    min-height: var(--nav-row-h);
    margin-top: 0;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-tertiary);
    text-align: left;
  }
  /* The whole row lights, the chevron's target included (card ux-124). */
  .account-row:hover .account:not(:disabled) {
    background: var(--surface-hover);
  }
  /* The chevron's place in the header; its 24 px target (AccountTwisty) lies over it. */
  .account .twisty-slot {
    flex: none;
    width: 12px;
    height: 12px;
  }
  .account-row :global(.atw) {
    left: calc(var(--space-2) - 6px);
  }
  .account-row.coloured :global(.atw) {
    left: calc(var(--space-3) - 6px);
  }
  /* The ring sits over the header's end; the header keeps that room so the count stops before it. */
  .account-row.has-ring .account {
    padding-right: calc(var(--space-2) + 16px + var(--space-3));
  }
  .account-row :global(.qr) {
    position: absolute;
    right: var(--space-2);
    top: 50%;
    margin-top: -8px;
  }
  /* The account colour as a 3 px bar at the header's edge, with two or more accounts (D50). */
  .account.coloured {
    position: relative;
  }
  .account.coloured::before {
    content: "";
    position: absolute;
    left: 0;
    top: 7px;
    bottom: 7px;
    width: 3px;
    border-radius: 2px;
    background: var(--acct);
  }
  .account.coloured {
    padding-left: var(--space-3);
  }
  /* A linked account sits under the account it is reached through (D50). */
  .account-row.linked,
  .account-row.linked + ul {
    margin-left: 14px;
    width: calc(100% - 14px);
  }
  .account .count {
    flex: none;
    margin-left: auto;
  }
  .account :global([data-account-title]) {
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  /* A mailbox another user shares (cards p4-16, p4-17). */
  .shared-pill {
    margin-left: var(--space-3);
    padding: 0 var(--space-2);
    border-radius: 999px;
    background: var(--surface-sunken);
    color: var(--text-secondary);
    font-size: 11px;
    line-height: 18px;
  }
  .folders .lock {
    display: inline-flex;
    margin-left: var(--space-2);
    color: var(--text-tertiary);
  }
  .pane-note {
    margin: 0;
    padding: var(--space-3) var(--space-4);
    font-size: var(--text-sm);
    border-top: 1px solid var(--line);
  }
  .folders li button {
    display: flex;
    justify-content: space-between;
    gap: var(--space-3);
    width: 100%;
    min-height: var(--nav-row-h);
    padding-right: var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-secondary);
    text-align: left;
  }
  .folders li button:hover {
    background: var(--surface-hover);
  }
  .folders li button.active {
    background: var(--surface-selected);
    color: var(--text);
    font-weight: var(--weight-strong);
  }
  .folders li button.active :global(.icon) {
    color: var(--accent);
    opacity: 1;
  }
  .folders li button.drop,
  .account.drop {
    outline: 2px dashed var(--accent);
    outline-offset: -2px;
    background: var(--accent-soft);
  }
  .account.dragging {
    background: var(--surface-raised);
    box-shadow: var(--shadow-2);
    opacity: 0.85;
  }
  .account.drop-before {
    box-shadow: 0 -2px 0 0 var(--accent);
  }
  .favourites {
    margin-bottom: var(--space-3);
  }
  /* A favourite or search folder of an account, with two or more accounts: its colour as a 3 px bar and its name (D56). */
  .marked {
    position: relative;
  }
  .marked::before {
    content: "";
    position: absolute;
    left: 0;
    top: 7px;
    bottom: 7px;
    width: 3px;
    border-radius: 2px;
    background: var(--acct);
  }
  .of-account {
    flex: none;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }
  .favourites ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .section {
    justify-content: flex-start;
    gap: var(--space-2);
    width: 100%;
    min-height: var(--nav-row-h);
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-weight: var(--weight-strong);
    letter-spacing: 0.06em;
    text-align: left;
    text-transform: uppercase;
  }
  .section:hover {
    background: var(--surface-hover);
  }
  .fav-head {
    display: flex;
    align-items: center;
  }
  .fav-head .section {
    flex: 0 1 auto;
    width: auto;
    min-width: 0;
  }
  /* The [?] keeps its place so the header does not jump; it shows when the list is empty, on hover and on focus. */
  .fav-q {
    flex: none;
    visibility: hidden;
  }
  .fav-head.empty .fav-q,
  .fav-head:hover .fav-q,
  .fav-head:focus-within .fav-q {
    visibility: visible;
  }
  .fav-desc {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .icon-button {
    margin-left: auto;
    align-self: center;
    display: inline-grid;
    place-items: center;
    width: var(--control-h-sm);
    height: var(--control-h-sm);
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text-tertiary);
  }
  .icon-button:hover {
    background: var(--surface-hover);
  }
  .icon-button[aria-pressed="true"] {
    background: var(--accent-soft);
    color: var(--accent-soft-text);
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
  /* Unread of "All accounts": the count without a chip (D50). */
  .count.plain {
    background: none;
    color: var(--text-tertiary);
  }
  .label {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* ---- Message list ---- */
  .list {
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow: hidden;
    background: var(--surface);
    border-right: 1px solid var(--line);
  }
  .list-head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-5) var(--space-3);
    border-bottom: 1px solid var(--line);
  }
  /* Line 1 is the folder, line 2 the account or mailbox, small and muted (card ux-66). Both are cut with an ellipsis
     where the pane is too narrow, so neither runs under Filter and Sort; the folder shows in full on hover. */
  .lt {
    flex: 1 1 auto;
    display: grid;
    gap: 1px;
    min-width: 0;
  }
  .lt h1 {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    line-height: 1.25;
  }
  .list-account {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    line-height: 1.3;
    white-space: nowrap;
  }
  :global(:root[data-density="comfortable"]) .list-account {
    font-size: var(--text-md);
  }
  /* The sort menu button and Save search (card p4-19): quiet, small, after the title. */
  .list-head .sort {
    flex: none;
    box-sizing: border-box;
    height: 28px;
    min-height: 0;
    padding: 0 var(--space-3);
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
    color: var(--text-secondary);
    white-space: nowrap;
  }
  .list-head .filter {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  :global(:root[data-density="comfortable"]) .list-head .sort {
    height: 30px;
    padding: 0 var(--space-4);
  }
  .list-head .sort.active {
    background: var(--surface-selected);
    color: var(--text);
  }
  .list-head .filter.active {
    color: var(--accent);
    font-weight: var(--weight-strong);
  }
  .list-head .save-search {
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  .list-head h1 {
    margin: 0;
    white-space: nowrap;
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  .note {
    margin: 0;
    padding: var(--space-2) var(--space-5);
    font-size: var(--text-sm);
    display: flex;
    justify-content: space-between;
    gap: var(--space-3);
  }

  .search-coverage {
    justify-content: flex-start;
    align-items: flex-start;
    color: var(--text-tertiary);
  }
  .search-coverage :global(svg) {
    flex-shrink: 0;
    margin-top: 2px;
  }

  /* ---- Reading pane ---- */
  .pane {
    min-width: 0;
    min-height: 0;
    background: var(--canvas);
  }
  .pad {
    padding: var(--space-5);
  }
  /* The reading pane with nothing selected (mockup "mail-states"). */
  .nothing {
    height: 100%;
    display: grid;
    align-content: center;
    justify-items: center;
    gap: var(--space-2);
    color: var(--text-tertiary);
    text-align: center;
  }
  .nothing p {
    margin: 0;
    font-size: var(--text-md);
  }
  .nothing .nothing-title {
    margin-top: var(--space-3);
    color: var(--text-secondary);
    font-size: var(--text-base);
    font-weight: var(--weight-strong);
  }
  .fatal {
    padding: var(--space-7);
  }
  .center {
    text-align: center;
  }
  /* A file dragged over the window (card p4-20). */
  .drop-target {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--canvas) 80%, transparent);
    border: 2px dashed var(--accent);
    pointer-events: none;
  }
  .drop-target p {
    margin: 0;
    padding: var(--space-4) var(--space-6);
    background: var(--surface);
    border-radius: var(--radius-md, 8px);
    color: var(--text-primary, inherit);
    font-size: var(--text-lg, 1.1rem);
    font-weight: var(--weight-strong);
  }
</style>
