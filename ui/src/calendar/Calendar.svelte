<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import type { Account, CalendarEvent, CalendarInfo, CoreBridge, DavSyncState, EventInput, Occurrence, Scope, ShowAs } from "../bridge";
  import CommandBar, { type Command, type SplitMenu } from "../lib/CommandBar.svelte";
  import EmptyState from "../lib/EmptyState.svelte";
  import Icon from "../lib/Icon.svelte";
  import { IS_MAC, shortcutFor, shortcutLabel, type ShortcutAction } from "../lib/shortcuts";
  import {
    addDays,
    civilAdd,
    colourIndex,
    isAllDayLike,
    localText,
    sameDay,
    startOfDay,
    step,
    todayAnchor,
    keepDays,
    viewDays,
    type View,
    setWeekStart,
  } from "./dates";
  import { shiftMs, spanLabel } from "./direct";
  import CalendarColourMenu from "./CalendarColourMenu.svelte";
  import { colourStyle } from "./colours";
  import { categoryStyle } from "../lib/categories";
  import type { CategoryDef } from "../bridge";
  import { isCalendarPrefKey, loadCalendarPrefs } from "./prefs";
  import { calendarShown } from "./visibility";
  import { loadNewEventPrefs, newEventOrder, pickCalendar, saveLastUsedCalendar } from "./newEvent";
  import EventEditor from "./EventEditor.svelte";
  import EventPopover from "./EventPopover.svelte";
  import MiniMonth from "./MiniMonth.svelte";
  import MonthGrid from "./MonthGrid.svelte";
  import ScopeDialog from "./ScopeDialog.svelte";
  import NotifyDialog from "./NotifyDialog.svelte";
  import TimeGrid from "./TimeGrid.svelte";
  import ShareDialog from "../lib/ShareDialog.svelte";
  import { isLinked, paneOrder, shareMenuLabel } from "../lib/sharing";
  import { accountColour, accountColourStyle } from "../lib/accounts";
  import ContextMenu, { type MenuItem } from "../lib/ContextMenu.svelte";
  import { eventMenu as buildEventMenu } from "../lib/contextMenus";
  import { showAsChoices } from "./rooms";
  import SubscribeForm from "../lib/SubscribeForm.svelte";
  import { calendarOnly } from "../lib/subscriptions";
  import { groupHead, syncLine, withPairs } from "../lib/dav";
  import DavEmptyBlock from "../lib/DavEmptyBlock.svelte";
  import CreateCollectionDialog from "../lib/CreateCollectionDialog.svelte";
  import { blockLabel, creatingText, emptyBlock, nextColour, type EmptyAction } from "../lib/davEmpty";
  import PaneInfo from "../lib/PaneInfo.svelte";
  import { paneNotes } from "../lib/paneNotes";
  import { SWATCHES } from "./colours";
  import type { RefusedCreate } from "../bridge";
  import { printDocument } from "../lib/print";
  import { calendarPrintDocument } from "../lib/printDoc";
  import { exportedText } from "../lib/filesInOut";
  import AccountTitle from "../lib/AccountTitle.svelte";
  import { calendarPrintData } from "./printData";
  import FailedChanges from "../lib/FailedChanges.svelte";
  import RefusedNotice from "../lib/RefusedNotice.svelte";
  import { moduleOf } from "../lib/refusedPim";
  import { visiblePoll } from "../lib/visiblePoll";
  import { refusedPim } from "../lib/refusedStore.svelte";

  /**
   * The Calendar module (P3): the command bar with New event and the views,
   * the pane with the mini month and the calendar list, and the day, work
   * week, week and month views. Reads only the local store; every change is
   * queued by the core. See "P3: calendar UI" in the architecture document.
   * Every account that offers calendars is shown at once, grouped by account,
   * on one grid (card ux-38, D50).
   */
  let {
    bridge,
    accounts,
    defaultAccountId = null,
    active,
    onmore,
    eventToShow = null,
    dayToShow = null,
    prefsVersion = 0,
    printRequest = 0,
    newEventRequest = null,
    onneweventused,
    newMenu,
    onnotice,
    onundo,
    onaddaccount,
    onchoosecalendar,
    onaccountserver,
    onaccountpassword,
    onreportproblem,
    onsync,
    oncompose,
    syncing = false,
  }: {
    bridge: CoreBridge;
    /** Opens a new message to these addresses from the account (Email attendees in an event's menu). */
    oncompose?: (accountId: number, to: string) => void;
    /** Every account, own and linked; those whose server offers calendars are read. */
    accounts: Account[];
    /** The account a new event goes to first (the default account for new messages). */
    defaultAccountId?: number | null;
    /** The module is shown; keys are handled only then. */
    active: boolean;
    /** Opens the More menu under the button. */
    onmore: (anchor: HTMLElement, hidden?: Command[]) => void;
    /** An event another window asked to show (a reminder's Open item). */
    eventToShow?: { eventId: number; recurrenceId: string | null; at: number } | null;
    /** A day another part of the app asked to show (the calendar peek and My Day in Mail, card ux-118). */
    dayToShow?: { day: number; at: number } | null;
    /** Bumped when Settings changed the work hours or week numbers (the web client's dialog shares the page, so no `storage` event fires). */
    prefsVersion?: number;
    /** Bumped by the app (the Print menu command) to print the shown view. */
    printRequest?: number;
    /** New event or New meeting from outside the module (the tray menu, card ux-107; the New menu, card ux-120): opens the editor once the calendars are read. */
    newEventRequest?: { meeting: boolean } | null;
    /** The request was taken. */
    onneweventused?: () => void;
    /** The menu of the arrow on New event (card ux-120). */
    newMenu?: () => SplitMenu;
    /** Tells the app to show a short result (an export finished). */
    onnotice?: (text: string) => void;
    /** Shows a result with Undo (8 seconds) and keeps `undo` for Cmd/Ctrl+Z for 60 seconds, as Mail does (card ux-114). */
    onundo?: (text: string, undo: () => void) => void;
    /** Add an account, from the empty state. */
    onaddaccount?: () => void;
    /** "Choose where new events go…" in the event editor: Settings, Calendar (card ux-89). */
    onchoosecalendar?: () => void;
    /** Opens an account's Server tab in Settings (a CalDAV account that cannot sign in). */
    onaccountserver?: (accountId: number) => void;
    /** Opens the password field of an account's settings (a refresh refused the password, card ux-80). */
    onaccountpassword?: (accountId: number) => void;
    /** Opens Report a problem (a server answered a refresh with an error, card ux-80). */
    onreportproblem?: (accountId: number) => void;
    /** Syncs every account now (the Sync command, F9); resolves when it is done. */
    onsync?: () => Promise<void>;
    /** A sync is running. */
    syncing?: boolean;
  } = $props();

  const calendar = $derived(bridge.calendar);
  const ZONE = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  const zoneLabel = ZONE.split("/").pop()?.replaceAll("_", " ") ?? ZONE;

  // ---- per-installation choices --------------------------------------------

  function read(key: string): string | null {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  }
  function write(key: string, value: string) {
    try {
      localStorage.setItem(key, value);
    } catch {
      // Lasts until the app closes.
    }
  }

  // Work hours and week numbers come from Settings (localStorage is shared by the windows).
  let prefs = $state(loadCalendarPrefs(() => localStorage));
  function readPrefs() {
    const read = loadCalendarPrefs(() => localStorage);
    prefs = read;
    // Date pickers outside the views follow it too (card p4-22). Read from
    // the local value: reading `prefs` here would make the effect below
    // depend on what it writes.
    setWeekStart(read.weekStart);
  }
  $effect(() => {
    void prefsVersion;
    readPrefs();
  });

  const VIEWS: View[] = ["day", "workweek", "week", "month"];
  const stored = read("calendarView");
  let view = $state<View>(VIEWS.includes(stored as View) ? (stored as View) : "workweek");
  // svelte-ignore state_referenced_locally
  let anchor = $state(todayAnchor(view, new Date()));
  let miniMonth = $state(startOfDay(Date.now()));
  let now = $state(Date.now());

  /** Calendars hidden in this installation, by account; the server's visibility is the default. */
  function loadHidden(): Record<string, number[]> {
    try {
      const v = JSON.parse(read("calendarHidden") ?? "{}") as unknown;
      return v && typeof v === "object" ? (v as Record<string, number[]>) : {};
    } catch {
      return {};
    }
  }
  let hiddenByAccount = $state(loadHidden());
  let shownByAccount = $state<Record<string, number[]>>(JSON.parse(read("calendarShown") ?? "{}") as Record<string, number[]>);

  function isShown(c: CalendarInfo): boolean {
    return calendarShown(hiddenByAccount, shownByAccount, accountOf(c.id)?.id, c);
  }

  function toggle(c: CalendarInfo) {
    setShown([c], !isShown(c));
  }

  /** Shows or hides calendars, remembered per account in this installation. */
  function setShown(list: CalendarInfo[], show: boolean) {
    let hiddenNext = hiddenByAccount;
    let shownNext = shownByAccount;
    for (const c of list) {
      const key = String(accountOf(c.id)?.id);
      const hidden = new Set(hiddenNext[key] ?? []);
      const shown = new Set(shownNext[key] ?? []);
      if (show) {
        hidden.delete(c.id);
        shown.add(c.id);
      } else {
        shown.delete(c.id);
        hidden.add(c.id);
      }
      hiddenNext = { ...hiddenNext, [key]: [...hidden] };
      shownNext = { ...shownNext, [key]: [...shown] };
    }
    hiddenByAccount = hiddenNext;
    shownByAccount = shownNext;
    write("calendarHidden", JSON.stringify(hiddenByAccount));
    write("calendarShown", JSON.stringify(shownByAccount));
  }

  // ---- account groups (D50) ---------------------------------------------------

  /** The menu of a subscribed calendar (Refresh), and where it opened. */
  let subscriptionMenu = $state<{ account: Account; x: number; y: number } | null>(null);
  /** The Add calendar menu, and where it opened. */
  let addMenu = $state<{ x: number; y: number } | null>(null);
  let subscribing = $state(false);
  let refreshing = $state<number | null>(null);

  async function refreshSubscription(a: Account) {
    refreshing = a.id;
    try {
      const r = await bridge.refreshSubscription(a.id);
      notice = r.full ? `${a.name} is up to date.` : `${a.name} has not changed.`;
    } catch (e) {
      notice = `${a.name}: ${e instanceof Error ? e.message : String(e)}`;
    } finally {
      refreshing = null;
    }
    await refresh();
  }

  function subscriptionItems(a: Account): MenuItem[] {
    const done = (work: () => void) => () => {
      subscriptionMenu = null;
      work();
    };
    const items: MenuItem[] = [{ label: refreshing === a.id ? "Refreshing…" : "Refresh", disabled: refreshing !== null, onselect: done(() => void refreshSubscription(a)) }];
    if (onaddaccount) items.push({ label: "Subscription settings…", separator: true, onselect: done(onaddaccount) });
    return items;
  }

  // ---- accounts without calendars (card ux-80) -------------------------------

  /** The account whose Create a calendar dialog is open. */
  let creatingFor = $state<Group | null>(null);

  function emptyAction(g: Group, action: EmptyAction) {
    const id = g.account.id;
    if (action === "create") creatingFor = g;
    else if (action === "password") onaccountpassword?.(id);
    else if (action === "server") onaccountserver?.(id);
    else if (action === "report") onreportproblem?.(id);
    else if (action === "retry") void bridge.refreshSubscription(id).catch(() => {}).then(refresh);
  }

  /** The colour of the bar before the account's name in the dialog. */
  function headColour(a: Account): string | null {
    const token = accountColour(accounts, groupHead(a, accounts).id);
    return token === null ? null : `var(--cal-${token})`;
  }

  async function createCalendar(g: Group, name: string, colour: string | null) {
    await bridge.createCollection(g.account.id, "calendar", name, colour);
    creatingFor = null;
    await refresh();
  }

  async function retryCreate(g: Group, r: RefusedCreate) {
    try {
      await bridge.retryCreateCollection(g.account.id, r.operationId);
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
    }
    await refresh();
  }

  /** Account groups collapsed in this installation. */
  let collapsed = $state<number[]>(JSON.parse(read("calendarCollapsed") ?? "[]") as number[]);
  function toggleCollapsed(id: number) {
    collapsed = collapsed.includes(id) ? collapsed.filter((x) => x !== id) : [...collapsed, id];
    write("calendarCollapsed", JSON.stringify(collapsed));
  }

  // ---- calendar colours -----------------------------------------------------

  let colourMenu = $state<{ c: CalendarInfo; anchor: DOMRect } | null>(null);
  /** The calendar in the Share dialog (cards p4-16, p4-17). */
  let shareCalendar = $state<CalendarInfo | null>(null);

  async function chooseColour(c: CalendarInfo, hex: string) {
    colourMenu = null;
    try {
      await calendar.setCalendarColor(c.id, hex);
    } catch (e) {
      notice = String(e);
    }
    await refresh();
  }

  // ---- reminders ------------------------------------------------------------

  async function showReminders() {
    try {
      if ((await calendar.reminders.show()) === 0) notice = "No reminders are due.";
    } catch (e) {
      notice = String(e);
    }
  }

  /** Goes to an event's day and shows its details (a reminder's Open item). */
  async function showEvent(eventId: number, recurrenceId: string | null) {
    try {
      const event = await calendar.loadEvent(eventId, recurrenceId);
      anchor = startOfDay(new Date(event.start));
      miniMonth = anchor;
      // The work week has no weekend to show the event on.
      if (view === "workweek" && [0, 6].includes(anchor.getDay())) view = "week";
      await refresh();
      // Without a recurrence id (a refused change's Open, card ux-87), the
      // series' first occurrence in view.
      const o = occurrences.find(
        (x) => x.eventId === eventId && (!x.recurring || recurrenceId === null || x.recurrenceId === recurrenceId),
      );
      if (!o) {
        notice = "The event is no longer in this calendar.";
        return;
      }
      selected = o;
      popover = { o, anchor: new DOMRect(Math.max(8, window.innerWidth / 2 - 160), 140, 0, 0) };
    } catch (e) {
      notice = String(e);
    }
  }
  // ---- refused changes (card ux-87) -------------------------------------------

  /** Calendar changes the server refused, every account's, newest first. */
  const refused = $derived(refusedPim.items.filter((r) => moduleOf(r) === "calendar"));
  /** The account a line names, when more than one account has calendars. */
  function refusedAccount(id: number): string | null {
    return accountGroups.length > 1 ? (accounts.find((a) => a.id === id)?.name ?? null) : null;
  }
  function dismissRefused(id: number, accountId: number) {
    const item = refusedPim.items.find((r) => r.id === id && r.accountId === accountId);
    if (item) void refusedPim.dismiss(bridge, item).catch((e: unknown) => (notice = String(e)));
  }
  /** "Couldn't save" at the bottom of the column: the notice in view and focused. */
  async function showRefused() {
    await tick();
    const n = document.getElementById("refused-calendar");
    n?.scrollIntoView({ block: "nearest" });
    n?.focus();
  }

  let lastShown = 0;
  $effect(() => {
    const request = eventToShow;
    if (!request || request.at === lastShown) return;
    lastShown = request.at;
    void showEvent(request.eventId, request.recurrenceId);
  });

  let lastDay = 0;
  $effect(() => {
    const request = dayToShow;
    if (!request || request.at === lastDay) return;
    lastDay = request.at;
    anchor = startOfDay(new Date(request.day));
    miniMonth = anchor;
    // The work week has no weekend to show the day in.
    if (view === "workweek" && [0, 6].includes(anchor.getDay())) view = "week";
  });

  // ---- data -----------------------------------------------------------------

  /** One account's calendars and its master list of categories. */
  interface Group {
    account: Account;
    calendars: CalendarInfo[];
    /** An event takes the colour of its first category in this list (card p4-23). */
    categories: CategoryDef[];
    /** Creates of calendars the server refused (card ux-80). */
    refused: RefusedCreate[];
  }
  /** Every account that offers calendars, each own account followed by its linked ones (D50). */
  let groups = $state<Group[]>([]);
  let occurrences = $state<Occurrence[]>([]);
  let loaded = $state(false);
  let error = $state<string | null>(null);

  /** The accounts that may have calendars: those whose server offers them, or not known yet. */
  const offering = $derived(withPairs(paneOrder(accounts.filter((a) => a.calendar !== false))));
  const calendars = $derived(groups.flatMap((g) => g.calendars));
  /** The block of an account without calendars in the app (card ux-80), or null. */
  function blockOf(g: Group) {
    if (g.calendars.length > 0) return null;
    return emptyBlock({
      kind: "calendar",
      host: g.account.host,
      state: davSync[g.account.id],
      canCreate: g.account.canCreateCalendars === true,
      refused: g.refused,
    });
  }
  const shownGroups = $derived(groups.filter((g) => g.calendars.length > 0 || blockOf(g) !== null));
  /** Accounts' own calendars, by account (D50). */
  const accountGroups = $derived(shownGroups.filter((g) => !calendarOnly(g.account)));
  /** Calendar subscriptions (card l-01, D59): one group of their own after the accounts' calendars. */
  const subscriptionGroups = $derived(shownGroups.filter((g) => calendarOnly(g.account)));
  /** The Subscriptions group is collapsed; kept with the account groups under id 0. */
  const SUBSCRIPTIONS = 0;
  /**
   * What the info button at the foot of the list says (card ux-113): accounts
   * with a Create row, and accounts without a group (their server has none
   * and cannot create one).
   */
  const info = $derived(
    paneNotes("calendar", {
      empty: accountGroups.flatMap((g) => {
        const b = blockOf(g);
        return b?.tone === "plain" && g.account.host ? [{ id: g.account.id, name: groupHead(g.account, accounts).name, host: g.account.host }] : [];
      }),
      hidden: paneOrder(accounts)
        // Shared mailboxes are not named: they belong to their parent; nor is
        // a mail account whose paired calendars are shown under its name.
        .filter(
          (a) =>
            !isLinked(a) &&
            !shownGroups.some((g) => g.account.id === a.id || g.account.pairedWith === a.id),
        )
        .map((a) => ({ id: a.id, name: a.name })),
    }),
  );
  const groupOfCalendar = $derived(new Map(groups.flatMap((g) => g.calendars.map((c) => [c.id, g] as const))));
  function accountOf(calendarId: number | null | undefined): Account | null {
    return calendarId == null ? null : (groupOfCalendar.get(calendarId)?.account ?? null);
  }
  const several = $derived(shownGroups.length > 1);

  // The same array while the period is the same: reading Settings again
  // (on focus, a storage event or a change in Settings) replaces `prefs`,
  // and a new array would drop a block waiting for its title (card rel-09).
  let shownDays: Date[] | null = null;
  const days = $derived.by(() => (shownDays = keepDays(shownDays, viewDays(view, anchor, prefs.weekStart))));
  const shownCalendars = $derived(new Set(calendars.filter(isShown).map((c) => c.id)));
  const visible = $derived(occurrences.filter((o) => o.calendarIds.some((id) => shownCalendars.has(id))));
  /** A calendar's place in the list: its preset colour when it has none. */
  const position = $derived(new Map(calendars.map((c, i) => [c.id, i] as const)));
  /** The account line of an event, with several accounts on the grid (D50). */
  const eventAccount = (o: Occurrence) => {
    if (!several) return null;
    const a = accountOf(o.calendarIds[0]);
    const head = a ? groupHead(a, accounts) : null;
    return head ? { name: head.name, style: accountColourStyle(accounts, head.id) } : null;
  };
  /** The account a new event goes to: the default account, else the first that has a calendar it may write to. */
  const defaultGroup = $derived(
    shownGroups.find((g) => g.account.id === defaultAccountId && g.calendars.some((c) => c.mayWrite)) ??
      shownGroups.find((g) => g.calendars.some((c) => c.mayWrite)) ??
      null,
  );

  /**
   * The custom properties of a calendar's colour: its own, else its
   * subscription's account colour (card l-01), else a preset by position.
   */
  const calendarStyle = (c: CalendarInfo | undefined) => {
    const owner = c ? groupOfCalendar.get(c.id)?.account : undefined;
    const token = owner && calendarOnly(owner) ? accountColour(accounts, owner.id) : null;
    return colourStyle(c?.color, token ?? colourIndex(c ? (position.get(c.id) ?? 0) : 0));
  };
  const styleOfCalendar = (id: number | null) =>
    calendarStyle(id === null ? (defaultGroup?.calendars.find((x) => x.mayWrite) ?? calendars.find((x) => x.mayWrite)) : calendars.find((x) => x.id === id));
  const styleOf = (o: Occurrence) => {
    const list = groupOfCalendar.get(o.calendarIds[0] ?? -1)?.categories ?? [];
    const first = (o.categories ?? []).map((n) => list.find((c) => c.name.toLowerCase() === n.trim().toLowerCase())).find(Boolean);
    return first ? categoryStyle(first.colour) : styleOfCalendar(o.calendarIds[0] ?? null);
  };
  const keyOf = (o: Occurrence) => `${o.eventId}/${o.recurrenceId ?? ""}`;
  const calendarName = (o: Occurrence) => calendars.find((c) => c.id === o.calendarIds[0])?.name ?? "Calendar";
  const mayWrite = (o: Occurrence) => o.calendarIds.every((id) => calendars.find((c) => c.id === id)?.mayWrite ?? false);

  let generation = 0;
  async function refresh() {
    const mine = ++generation;
    const from = days[0] ?? anchor;
    const until = addDays(days[days.length - 1] ?? anchor, 1);
    try {
      // Each account's calendars and occurrences from the store, merged on one grid (D50).
      const read = await Promise.all(
        offering.map(async (account) => {
          const [cals, list, cats, refused] = await Promise.all([
            calendar.listCalendars(account.id),
            calendar.listOccurrences(account.id, Math.floor(from.getTime() / 1000), Math.floor(until.getTime() / 1000), ZONE),
            bridge.getCategoryList(account.id).catch(() => []),
            account.canCreateCalendars ? bridge.listRefusedCreates(account.id).catch(() => []) : Promise.resolve([]),
          ]);
          return { group: { account, calendars: cals, categories: cats, refused }, list };
        }),
      );
      if (mine !== generation) return;
      groups = read.map((r) => r.group);
      occurrences = read.flatMap((r) => r.list);
      error = null;
      loaded = true;
    } catch (e) {
      if (mine === generation) error = String(e);
    }
  }

  $effect(() => {
    // Read again when the accounts or the shown days change.
    void offering;
    void days;
    void refresh();
  });

  /** The refresh of each CalDAV and CardDAV account (card p5-15). */
  let davSync = $state<Record<number, DavSyncState>>({});
  let stopDavSync: (() => void) | undefined;
  // Opening the module refreshes CalDAV calendars last refreshed more than
  // five minutes ago (D83, "Sync timing").
  let wasActive = false;
  $effect(() => {
    if (active && !wasActive) void bridge.syncPimOnOpen("calendar").catch(() => {});
    wasActive = active;
  });
  let stopChanged: (() => void) | undefined;
  let stopPimChanged: (() => void) | undefined;
  let stopTick: (() => void) | undefined;
  onMount(() => {
    window.addEventListener("storage", onStorage);
    window.addEventListener("focus", readPrefs);
    // A sync (after the queue sent a change, or from another device) is announced as a mail change.
    void bridge.onMailChanged(() => void refresh()).then((stop) => (stopChanged = stop));
    // Push can sync the calendars alone (card p4-10).
    void bridge
      .onPimChanged((e) => {
        if (e.calendar) void refresh();
      })
      .then((stop) => (stopPimChanged = stop));
    // Only while the window shows (card perf-09); it reads again at once when it shows again.
    stopTick = visiblePoll(
      () => {
        now = Date.now();
        if (active) void refresh();
      },
      30_000,
      document,
    );
    void bridge
      .davSyncStates()
      .then((list) => {
        for (const st of list) davSync[st.accountId] = st;
      })
      .catch(() => {});
    void bridge
      .onDavSync((st) => {
        davSync[st.accountId] = st;
        if (!st.syncing) void refresh();
      })
      .then((stop) => (stopDavSync = stop));
  });
  function onStorage(e: StorageEvent) {
    if (isCalendarPrefKey(e.key)) readPrefs();
  }
  onDestroy(() => {
    window.removeEventListener("storage", onStorage);
    window.removeEventListener("focus", readPrefs);
    stopChanged?.();
    stopPimChanged?.();
    stopDavSync?.();
    stopTick?.();
  });

  // ---- navigation -----------------------------------------------------------

  function setView(v: View) {
    // While the view is on today, the new one opens on today too (F23).
    const onToday = sameDay(anchor, todayAnchor(view, new Date()));
    view = v;
    write("calendarView", v);
    if (onToday) {
      anchor = todayAnchor(v, new Date());
      miniMonth = anchor;
    }
  }
  function go(dir: 1 | -1) {
    anchor = step(view, anchor, dir);
    miniMonth = anchor;
  }
  function today() {
    anchor = todayAnchor(view, new Date());
    miniMonth = anchor;
  }
  function pick(day: Date) {
    anchor = day;
    miniMonth = day;
  }

  const heading = $derived.by(() => {
    const first = days[0] ?? anchor;
    const last = days[days.length - 1] ?? anchor;
    if (view === "day") return first.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
    if (view === "month") return anchor.toLocaleDateString(undefined, { month: "long", year: "numeric" });
    const sameMonth = first.getMonth() === last.getMonth();
    const a = first.toLocaleDateString(undefined, sameMonth ? { day: "numeric" } : { day: "numeric", month: "long" });
    const b = last.toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" });
    return `${a} – ${b}`;
  });

  // ---- printing and export (card p4-20) -------------------------------------

  /** Prints the shown view: the day, week or month as it is, on the viewer's clock. */
  async function printView() {
    const colourOf = (o: Occurrence) => calendars.find((c) => c.id === o.calendarIds[0])?.color ?? null;
    const data = calendarPrintData(
      view,
      anchor,
      days,
      visible.map((o) => ({ start: o.start, end: o.end, allDay: o.allDay, title: o.title, location: o.location, colour: colourOf(o) })),
      heading,
    );
    try {
      await printDocument(bridge, calendarPrintDocument(data));
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
    }
  }

  // Taken once the calendars are read, so the editor does not open before the module knows which calendars can be changed.
  $effect(() => {
    const request = newEventRequest;
    if (!request || !loaded) return;
    onneweventused?.();
    newEvent(undefined, undefined, false, undefined, undefined, request.meeting);
  });

  let lastPrint = 0;
  $effect(() => {
    const request = printRequest;
    if (request === lastPrint) return;
    lastPrint = request;
    if (active && request > 0) void printView();
  });

  /** Saves every event of the default account's calendars as an .ics file. */
  async function exportEvents() {
    const target = defaultGroup?.account ?? shownGroups[0]?.account;
    if (!target) return;
    try {
      const file = await bridge.exportCalendar(target.id, null);
      if (file) onnotice?.(exportedText("events", file));
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
    }
  }

  // ---- selection, popover, editor ------------------------------------------

  let selected = $state<Occurrence | null>(null);
  let popover = $state<{ o: Occurrence; anchor: DOMRect } | null>(null);
  let asking = $state<{ o: Occurrence; action: "open" | "delete" } | null>(null);
  let editor = $state<
    | { event: CalendarEvent | null; scope: Scope; initial: { start: string; end: string; allDay: boolean; calendarId: number | null; title?: string; meeting?: boolean } }
    | null
  >(null);
  let notice = $state<string | null>(null);

  /**
   * What the editor offers: a new event any calendar of any account, starting
   * on the default account; an existing event only its own account's
   * calendars (D50).
   */
  /** The calendars a new event may go to, the default account's first: the order the fallback reads them in. */
  function newEventCalendars() {
    return newEventOrder(
      shownGroups.map((g) => ({ accountId: g.account.id, calendars: g.calendars })),
      defaultAccountId,
    );
  }
  /** Accounts that have at least one calendar: with two or more, calendars are named with their account (card ux-89). */
  const accountsWithCalendars = $derived(groups.filter((g) => g.calendars.length > 0).length);

  function editorAccounts(event: CalendarEvent | null, calendarId: number | null) {
    const home = accountOf(event?.calendarIds[0] ?? calendarId) ?? defaultGroup?.account ?? shownGroups[0]?.account ?? accounts[0];
    const list = event ? (groups.find((g) => g.account.id === home?.id)?.calendars ?? []) : newEventCalendars();
    return {
      calendars: list,
      hiddenCalendars: new Set(calendars.filter((c) => !isShown(c)).map((c) => c.id)),
      severalAccounts: accountsWithCalendars > 1,
      accountId: home?.id ?? 0,
      ownAddress: home ? (home.ownerEmail ?? home.username) : "",
      categories: groups.find((g) => g.account.id === home?.id)?.categories ?? [],
      accountOfCalendar: (id: number | null) => {
        const a = accountOf(id);
        return a ? { id: a.id, name: groupHead(a, accounts).name, address: a.ownerEmail ?? a.username } : null;
      },
    };
  }

  function select(o: Occurrence, el: HTMLElement) {
    selected = o;
    popover = { o, anchor: el.getBoundingClientRect() };
  }

  /** New meeting from the menu of empty time: the editor at those times, with the attendees field focused (card ux-117). */
  function newMeeting(start: Date, end: Date, allDay: boolean) {
    newEvent(start, end, allDay, undefined, undefined, true);
  }

  function newEvent(start?: Date, end?: Date, allDay = false, title?: string, calendarId?: number, meeting = false) {
    if (!calendars.some((c) => c.mayWrite)) {
      notice = calendars.length === 0
        ? "No account has calendars yet. If a server offers calendars, they appear after the next sync."
        : "None of your calendars can be changed.";
      return;
    }
    const s = start ?? nextHalfHour();
    const e = end ?? new Date(s.getTime() + 30 * 60_000);
    popover = null;
    // The calendar: the only one shown (from the grid), Settings, then the fallback (card ux-89).
    const picked = pickCalendar({
      calendars: newEventCalendars(),
      shown: shownCalendars,
      fromGrid: start !== undefined,
      prefs: loadNewEventPrefs(() => localStorage),
    });
    editor = {
      event: null,
      scope: "series",
      initial: { start: localText(s), end: localText(e), allDay, calendarId: calendarId ?? picked.id, ...(title ? { title } : {}), ...(meeting ? { meeting } : {}) },
    };
  }

  function nextHalfHour(): Date {
    const base = new Date(anchor);
    const n = new Date();
    base.setHours(n.getHours(), n.getMinutes() < 30 ? 30 : 60, 0, 0);
    return base;
  }

  async function open(o: Occurrence, scope: Scope) {
    popover = null;
    try {
      const event = await calendar.loadEvent(o.eventId, scope === "series" ? null : o.recurrenceId);
      // "This and following" edits start from the occurrence's values but keep its id.
      const forEditor = scope === "series" ? event : { ...event, recurrenceId: o.recurrenceId };
      editor = { event: forEditor, scope, initial: { start: event.start, end: event.end, allDay: event.allDay, calendarId: null } };
    } catch (e) {
      notice = String(e);
    }
  }

  function edit(o: Occurrence) {
    popover = null;
    if (o.recurring && mayWrite(o)) asking = { o, action: "open" };
    else void open(o, "series");
  }

  function remove(o: Occurrence) {
    popover = null;
    if (o.recurring) asking = { o, action: "delete" };
    else void removeWith(o, "series");
  }

  // ---- the menu of an event (card ux-112) ----------------------------------------

  /** The open event menu: where, for which occurrence, and the event as loaded (null when it could not be). */
  let eventMenu = $state<{ o: Occurrence; x: number; y: number; event: CalendarEvent | null } | null>(null);

  /** Opens the menu of an occurrence; the event is read first so the menu shows what applies to it. */
  async function openEventMenu(o: Occurrence, x: number, y: number) {
    popover = null;
    selected = o;
    let event: CalendarEvent | null = null;
    try {
      event = await calendar.loadEvent(o.eventId, o.recurrenceId);
    } catch {
      // The menu still offers Open and Delete.
    }
    eventMenu = { o, x, y, event };
  }

  /** The editor's input with nothing changed but `patch`: the unchanged parts are sent as "keep". */
  function patched(ev: CalendarEvent, patch: Partial<EventInput>): EventInput {
    return {
      title: ev.title,
      description: ev.description,
      location: ev.location,
      start: ev.start,
      end: ev.end,
      timeZone: ev.timeZone,
      allDay: ev.allDay,
      repeatChanged: false,
      repeat: null,
      reminderChanged: false,
      reminderMinutes: ev.reminderMinutes,
      ...patch,
    };
  }

  async function changeEvent(ev: CalendarEvent, patch: Partial<EventInput>) {
    try {
      await calendar.updateEvent(ev.eventId, null, "series", patched(ev, patch), null, false);
    } catch (e) {
      notice = String(e);
    }
    await refresh();
  }

  const eventMenuItems = $derived.by((): MenuItem[] => {
    const m = eventMenu;
    if (!m) return [];
    const { o, event: ev } = m;
    const done = (work: () => void) => () => {
      eventMenu = null;
      work();
    };
    const writable = mayWrite(o);
    const attendees = (ev?.attendees ?? []).map((a) => a.email);
    const account = accountOf(o.calendarIds[0]);
    const master = groups.find((g) => g.account.id === account?.id)?.categories ?? [];
    const names = [...master.map((c) => c.name), ...(ev?.categories ?? []).filter((n) => !master.some((c) => c.name.toLowerCase() === n.toLowerCase()))];
    const has = (n: string) => (ev?.categories ?? []).some((c) => c.toLowerCase() === n.toLowerCase());
    const answer = (r: "accepted" | "tentative" | "declined") => () => {
      void (async () => {
        try {
          await calendar.respondEvent?.(o.eventId, r);
        } catch (e) {
          notice = String(e);
        }
        await refresh();
      })();
    };
    const showAs: ShowAs = ev?.showAs ?? "busy";
    return buildEventMenu({
      canAnswer: ev?.canRespond === true && calendar.respondEvent !== undefined,
      answer: ev?.myStatus === "accepted" || ev?.myStatus === "tentative" || ev?.myStatus === "declined" ? ev.myStatus : null,
      readOnly: !writable || ev === null,
      hasAttendees: attendees.length > 0 && account !== null && oncompose !== undefined,
      private: ev?.private === true,
      canSetPrivate: ev?.isOrganizer === true,
      organizer: ev?.isOrganizer === true && ev.canNotify === true,
      showAs: showAsChoices(ev?.isOrganizer === true).map((c) => ({
        label: c.label,
        checked: showAs === c.value,
        radio: true,
        onselect: done(() => ev && void changeEvent(ev, { showAs: c.value })),
      })),
      categorize: names.map((n) => ({
        label: n,
        checked: has(n),
        dot: categoryStyle(master.find((c) => c.name === n)?.colour ?? 1),
        onselect: done(() => ev && void changeEvent(ev, { categories: has(n) ? (ev.categories ?? []).filter((c) => c.toLowerCase() !== n.toLowerCase()) : [...(ev.categories ?? []), n] })),
      })),
      run: {
        open: done(() => edit(o)),
        accept: done(answer("accepted")),
        tentative: done(answer("tentative")),
        decline: done(answer("declined")),
        togglePrivate: done(() => ev && void changeEvent(ev, { private: !(ev.private === true) })),
        email: done(() => account && oncompose?.(account.id, attendees.join(", "))),
        remove: done(() => remove(o)),
      },
    });
  });

  /** A move or deletion of a meeting the user organizes, waiting for "send or not". */
  let notifying = $state<{
    action: "move" | "delete";
    title: string;
    attendees: number;
    /** The new and the old time, for a move or a change of length (card ux-114). */
    change: { now: string; was: string } | null;
    run: (notify: boolean) => Promise<void>;
  } | null>(
    null,
  );

  /**
   * The number of attendees who would be notified (0 when the event is not a
   * meeting the user may notify for), and whether someone else organizes it.
   */
  async function meetingSize(eventId: number): Promise<{ size: number; foreign: boolean }> {
    if (!calendar.scheduling) return { size: 0, foreign: false };
    try {
      const ev = await calendar.loadEvent(eventId, null);
      return { size: ev.canNotify ? (ev.attendees?.length ?? 0) : 0, foreign: ev.isOrganizer === false };
    } catch {
      return { size: 0, foreign: false };
    }
  }

  async function askOrRun(
    action: "move" | "delete",
    eventId: number,
    title: string,
    run: (notify: boolean, foreign: boolean) => Promise<void>,
    change: { now: string; was: string } | null = null,
  ) {
    const { size, foreign } = await meetingSize(eventId);
    if (size > 0) notifying = { action, title, attendees: size, change, run: (notify) => run(notify, foreign) };
    else await run(false, foreign);
  }

  function deleteEvent(eventId: number, recurrenceId: string | null, scope: Scope, title: string) {
    editor = null;
    selected = null;
    void askOrRun("delete", eventId, title, async (notify) => {
      try {
        await calendar.deleteEvent(eventId, recurrenceId, scope, notify);
      } catch (e) {
        notice = String(e);
      }
      await refresh();
    });
  }

  function removeWith(o: Occurrence, scope: Scope) {
    deleteEvent(o.eventId, o.recurrenceId, scope, o.title);
  }

  // ---- direct manipulation of the time grid (card ux-114) -------------------------
  //
  // A drag is one change through the operation queue, shown at once, then
  // "Send the update?" for a meeting the user organises, then an Undo notice.
  // Undo queues the opposite change; the first one was sent as usual.

  const dayTime = (ms: number) =>
    `${new Date(ms).toLocaleDateString(undefined, { weekday: "short" })} ${new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
  const clockText = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const fullSpan = (start: number, end: number) =>
    `${new Date(start).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" })}, ${clockText(start)} – ${clockText(end)}`;
  /** The time of an occurrence for the "Send the update?" lines: the days for an all-day or multi-day one, else the day and times. */
  const spanText = (o: Occurrence, start: number, end: number) =>
    isAllDayLike(o) ? spanLabel(new Date(start), new Date(end - 1)) : fullSpan(start, end);
  /** The words for where an occurrence went: the day for an all-day one, else the weekday and time. */
  const whereText = (o: Occurrence, start: number) =>
    isAllDayLike(o) ? new Date(start).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" }) : dayTime(start);
  const quoted = (o: Occurrence) => `“${o.title || "(No title)"}”`;

  /** Shows the result with Undo, which Cmd/Ctrl+Z repeats for a minute. */
  function offerUndo(text: string, undo: () => void) {
    if (onundo) onundo(text, undo);
    else onnotice?.(text);
  }

  /**
   * Changes the time of an occurrence and offers Undo. `apply` and `revert`
   * are the change and its opposite; the dialog (and Undo's, when the update
   * was sent) shows the old and the new time.
   */
  async function retime(
    o: Occurrence,
    now: { start: number; end: number },
    text: (foreign: boolean) => string,
    apply: (notify: boolean) => Promise<void>,
    revert: (notify: boolean) => Promise<void>,
  ) {
    popover = null;
    const was = { start: o.start, end: o.end };
    await askOrRun(
      "move",
      o.eventId,
      o.title,
      async (notify, foreign) => {
        try {
          await apply(notify);
        } catch (e) {
          notice = String(e);
          await refresh();
          return;
        }
        await refresh();
        offerUndo(text(foreign), () => {
          const back = async (n: boolean) => {
            try {
              await revert(n);
            } catch (e) {
              notice = String(e);
            }
            await refresh();
          };
          if (notify) void askOrRun("move", o.eventId, o.title, back, { now: spanText(o, was.start, was.end), was: spanText(o, now.start, now.end) });
          else void back(false);
        });
      },
      { now: spanText(o, now.start, now.end), was: spanText(o, was.start, was.end) },
    );
  }

  async function moved(o: Occurrence, delta: number) {
    // Whole days keep the time of day across a change to or from summer time.
    const now = { start: shiftMs(o.start, delta), end: shiftMs(o.end, delta) };
    await retime(
      o,
      now,
      (foreign) =>
        o.recurring
          ? `Moved this ${quoted(o)} only`
          : `Moved ${quoted(o)} to ${whereText(o, now.start)}${foreign ? ". Only your calendar changed" : ""}`,
      (notify) => calendar.moveEvent(o.eventId, o.recurrenceId, delta, notify),
      (notify) => calendar.moveEvent(o.eventId, o.recurrenceId, -delta, notify),
    );
  }

  /** Sets an occurrence's start and end `startBy` and `endBy` seconds later, on the event's own clock. */
  async function shiftTimes(o: Occurrence, startBy: number, endBy: number, notify: boolean) {
    const ev = await calendar.loadEvent(o.eventId, o.recurrenceId);
    const fields = patched(ev, { start: civilAdd(ev.start, startBy), end: civilAdd(ev.end, endBy) });
    await calendar.updateEvent(o.eventId, o.recurrenceId, o.recurring ? "occurrence" : "series", fields, null, notify);
  }

  async function resized(o: Occurrence, startBy: number, endBy: number) {
    const now = { start: shiftMs(o.start, startBy), end: shiftMs(o.end, endBy) };
    await retime(
      o,
      now,
      () => (o.recurring ? `Changed this ${quoted(o)} only` : `Changed ${quoted(o)} to ${isAllDayLike(o) ? spanText(o, now.start, now.end) : `${clockText(now.start)} – ${clockText(now.end)}`}`),
      (notify) => shiftTimes(o, startBy, endBy, notify),
      (notify) => shiftTimes(o, -startBy, -endBy, notify),
    );
  }

  /** The calendar a copy goes to: the original's when it may be changed, else the one new events start in (card ux-89). */
  function copyTarget(o: Occurrence): number | null {
    const own = o.calendarIds[0];
    if (own !== undefined && mayWrite(o)) return own;
    return pickCalendar({ calendars: newEventCalendars(), shown: shownCalendars, fromGrid: true, prefs: loadNewEventPrefs(() => localStorage) }).id;
  }

  /** The copy of an event, `delta` seconds later: its fields but not its attendees or its repeat rule. */
  async function copied(o: Occurrence, delta: number) {
    popover = null;
    const target = copyTarget(o);
    const account = accountOf(target);
    if (target === null || !account) {
      notice = "None of your calendars can be changed.";
      return;
    }
    let id: number;
    try {
      const ev = await calendar.loadEvent(o.eventId, o.recurrenceId);
      if (ev.masked) {
        notice = "A private event in someone else's calendar can't be copied.";
        return;
      }
      id = await calendar.createEvent(
        account.id,
        target,
        {
          title: ev.title,
          description: ev.description,
          location: ev.location,
          start: civilAdd(ev.start, delta),
          end: civilAdd(ev.end, delta),
          timeZone: ev.allDay ? null : ev.timeZone,
          allDay: ev.allDay,
          repeatChanged: false,
          repeat: null,
          reminderChanged: true,
          reminderMinutes: ev.reminderMinutes,
          categories: ev.categories ?? null,
          showAs: ev.showAs ?? null,
          private: ev.private ?? null,
        },
        false,
      );
    } catch (e) {
      notice = String(e);
      return;
    }
    await refresh();
    offerUndo(`Copied ${quoted(o)} to ${whereText(o, shiftMs(o.start, delta))}`, () => void removeCreated(id));
  }

  async function removeCreated(eventId: number) {
    try {
      await calendar.deleteEvent(eventId, null, "series", false);
    } catch (e) {
      notice = String(e);
    }
    await refresh();
  }

  /** Enter in the title field of a block made by dragging: saved to the chosen calendar, like Save in the editor. */
  async function quickCreate(start: Date, end: Date, title: string, calendarId: number, allDay = false) {
    const account = accountOf(calendarId);
    if (!account) return;
    let id: number;
    try {
      id = await calendar.createEvent(
        account.id,
        calendarId,
        {
          title,
          description: null,
          location: null,
          start: localText(start),
          end: localText(end),
          timeZone: allDay ? null : ZONE,
          allDay,
          repeatChanged: false,
          repeat: null,
          reminderChanged: true,
          reminderMinutes: 15,
        },
        false,
      );
    } catch (e) {
      notice = String(e);
      return;
    }
    saveLastUsedCalendar(() => localStorage, calendarId);
    await refresh();
    offerUndo("Event created", () => void removeCreated(id));
  }

  const groupNameOf = (calendarId: number) => {
    const a = accountOf(calendarId);
    return a ? groupHead(a, accounts).name : null;
  };
  /** The calendars the quick-create strip offers, in the order of the editor's list. */
  const quickCalendars = $derived(
    newEventCalendars()
      .filter((c) => c.mayWrite)
      .map((c) => ({ id: c.id, name: c.name, group: several ? groupNameOf(c.id) : null })),
  );
  const quickCalendarId = $derived(
    pickCalendar({ calendars: newEventCalendars(), shown: shownCalendars, fromGrid: true, prefs: loadNewEventPrefs(() => localStorage) }).id,
  );

  function chosen(scope: Scope) {
    const a = asking;
    asking = null;
    if (!a) return;
    if (a.action === "delete") void removeWith(a.o, scope);
    else void open(a.o, scope);
  }

  // ---- keys -----------------------------------------------------------------

  function typing(target: EventTarget | null): boolean {
    return target instanceof HTMLElement && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));
  }

  function keydown(e: KeyboardEvent) {
    if (!active || editor || asking) return;
    if (e.key === "Escape" && popover) {
      popover = null;
      return;
    }
    if (typing(e.target)) return;
    const action = shortcutFor(e, IS_MAC);
    const run: Partial<Record<ShortcutAction, () => void>> = {
      new: () => newEvent(),
      viewDay: () => setView("day"),
      viewWorkWeek: () => setView("workweek"),
      viewWeek: () => setView("week"),
      viewMonth: () => setView("month"),
      periodPrevious: () => go(-1),
      periodNext: () => go(1),
      today,
      delete: () => {
        if (selected && mayWrite(selected)) remove(selected);
      },
      sync: () => void onsync?.().then(refresh, (err) => (notice = err instanceof Error ? err.message : String(err))),
    };
    const f = action ? run[action] : undefined;
    if (f && !(e.repeat && action === "delete")) {
      e.preventDefault();
      f();
    } else if (e.key === "Enter" && selected) {
      e.preventDefault();
      edit(selected);
    }
  }

  const hint = (a: ShortcutAction) => shortcutLabel(a, IS_MAC);
  const commands = $derived.by(() => {
    const none = loaded && calendars.length === 0;
    const primary: Command = { id: "new", label: "New event", icon: "plus", title: `New event (${hint("new")})`, disabled: none, run: () => newEvent(), menu: newMenu?.() };
    const viewCmd = (v: View, label: string, a: ShortcutAction): Command => ({
      id: v,
      label,
      icon: "calendar",
      title: `${label} (${hint(a)})`,
      hint: hint(a),
      pressed: view === v,
      run: () => setView(v),
    });
    const groups: Command[][] = [
      [viewCmd("day", "Day", "viewDay"), viewCmd("workweek", "Work week", "viewWorkWeek"), viewCmd("week", "Week", "viewWeek"), viewCmd("month", "Month", "viewMonth")],
      [
        {
          id: "delete",
          label: "Delete",
          icon: "trash",
          title: `Delete (${hint("delete")})`,
          hint: hint("delete"),
          disabled: selected === null || !mayWrite(selected),
          run: () => selected && remove(selected),
        },
      ],
    ];
    const trailing: Command[] = [
      { id: "print", label: "Print", icon: "print", title: `Print this view (${hint("print")})`, hint: hint("print"), run: () => void printView() },
      { id: "export", label: "Export", icon: "import", title: "Save the calendars' events as an .ics file", disabled: none, run: () => void exportEvents() },
      { id: "reminders", label: "Reminders", icon: "bell", title: "Show the Reminders window", run: () => void showReminders() },
      { id: "more", label: "More", icon: "more", title: "More commands", run: onmore },
    ];
    const sync: Command = {
      id: "sync",
      label: syncing ? "Syncing…" : "Sync",
      icon: "sync",
      title: syncing ? "Syncing every account… Press Esc to stop" : `Sync (${hint("sync")}): check every account now`,
      hint: hint("sync"),
      pressed: syncing,
      busy: syncing,
      run: () => void onsync?.().then(refresh, (err) => (notice = err instanceof Error ? err.message : String(err))),
    };
    return { primary, sync, groups, trailing };
  });
</script>

<svelte:window onkeydown={keydown} />

<CommandBar label="Calendar commands" primary={commands.primary} sync={commands.sync} groups={commands.groups} trailing={commands.trailing} />
<div class="calendar">
  <aside class="side" aria-label="Calendars" aria-describedby={loaded && info.notes.length > 0 ? "cal-info-desc" : undefined}>
    <MiniMonth
      month={miniMonth}
      shown={view === "month" ? [] : days}
      today={startOfDay(now)}
      onpick={pick}
      onmonth={(m) => (miniMonth = m)}
      weekNumbers={prefs.weekNumbers}
      weekStart={prefs.weekStart}
    />
    <div class="list">
      {#each accountGroups as g (g.account.id)}
        {@const account = g.account}
        {@const head = groupHead(account, accounts)}
        {@const open = !collapsed.includes(account.id)}
        {@const block = blockOf(g)}
        {@const line = block ? null : syncLine(davSync[account.id], account.dav ? account.host : null, "calendars")}
        <button
          class="group"
          class:linked={isLinked(account)}
          class:coloured={accountColour(accounts, head.id) !== null}
          style={accountColourStyle(accounts, head.id)}
          aria-expanded={open}
          title={open ? "Collapse" : "Expand"}
          onclick={() => toggleCollapsed(account.id)}
        >
          <span class="chevron" class:open aria-hidden="true"><Icon name="chevronRight" size={12} /></span>
          <AccountTitle name={head.name} address={head.username} />
          {#if isLinked(account)}<span class="shared-pill">Shared</span>{/if}
        </button>
        {#if line && !line.error}
          <div class="dav-st" data-dav-sync={account.id}><span class="spin-icon"><Icon name="sync" size={11} /></span>{line.text}</div>
        {:else if line}
          <button class="dav-st err" data-dav-sync={account.id} onclick={() => onaccountserver?.(account.id)}>{line.text}</button>
        {/if}
        {#if block && account.host}
          <DavEmptyBlock
            {block}
            accountId={account.id}
            label={blockLabel(head.name, "calendar", account.host)}
            onaction={(a) => emptyAction(g, a)}
            onretry={(r) => void retryCreate(g, r)}
          />
        {/if}
        {#if open}
      {#each g.calendars as c (c.id)}
        <div class="cal" class:linked={isLinked(account)} style={calendarStyle(c)}>
          <label class="pick">
            <input type="checkbox" checked={isShown(c)} onchange={() => toggle(c)} />
            <span class="name">{c.name}</span>
            {#if !c.mayWrite}<span class="ro" role="img" aria-label="Read-only" title="Read-only"><Icon name="lock" size={12} /></span>{/if}
            {#if c.creating && !c.waiting}<span class="ro" data-creating={c.id}>{creatingText(c, account.host)}</span>{/if}
            {#if c.waiting}<span class="ro" data-waiting={c.id} title={creatingText(c, account.host)}>Waiting</span>{/if}
          </label>
          {#if c.canShare}
            <button
              class="quiet more"
              aria-label="Share {c.name}"
              title={shareMenuLabel("calendar")}
              onclick={() => (shareCalendar = c)}
              ><Icon name="user" size={14} /></button
            >
          {/if}
          {#if c.mayWrite}
            <button
              class="quiet more"
              aria-label="Colour of {c.name}"
              title="Change colour"
              onclick={(e) => (colourMenu = { c, anchor: e.currentTarget.getBoundingClientRect() })}
              ><Icon name="more" size={14} /></button
            >
          {/if}
        </div>
      {/each}
        {/if}
      {/each}
      {#if subscriptionGroups.length > 0}
        {@const open = !collapsed.includes(SUBSCRIPTIONS)}
        <button class="group" aria-expanded={open} title={open ? "Collapse" : "Expand"} onclick={() => toggleCollapsed(SUBSCRIPTIONS)} data-subscriptions-group>
          <span class="chevron" class:open aria-hidden="true"><Icon name="chevronRight" size={12} /></span>
          <span class="acct-name">Subscriptions</span>
        </button>
        {#if open}
          {#each subscriptionGroups as g (g.account.id)}
            {@const account = g.account}
            {#each g.calendars as c (c.id)}
              <!-- svelte-ignore a11y_no_static_element_interactions (the More button opens the same menu) -->
              <div
                class="cal"
                style={calendarStyle(c)}
                data-subscription={account.id}
                oncontextmenu={(e) => {
                  e.preventDefault();
                  subscriptionMenu = { account, x: e.clientX, y: e.clientY };
                }}
              >
                <label class="pick">
                  <input type="checkbox" checked={isShown(c)} onchange={() => toggle(c)} />
                  <span class="name">{c.name}</span>
                  <span class="ro" role="img" aria-label="Read-only" title="Read-only: a subscription to a published calendar"><Icon name="lock" size={12} /></span>
                </label>
                <button
                  class="quiet more"
                  aria-label="Actions for {c.name}"
                  aria-haspopup="menu"
                  title="Refresh"
                  onclick={(e) => {
                    const r = e.currentTarget.getBoundingClientRect();
                    subscriptionMenu = { account, x: r.left, y: r.bottom + 4 };
                  }}><Icon name="more" size={14} /></button
                >
              </div>
            {/each}
          {/each}
        {/if}
      {/if}
      {#if bridge.offersSubscriptions}
        <button
          class="quiet add-calendar"
          aria-haspopup="menu"
          data-add-calendar
          onclick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            addMenu = { x: r.left, y: r.bottom + 4 };
          }}><Icon name="plus" size={14} />Add calendar</button
        >
      {/if}
    </div>
    <div class="couldnt"><FailedChanges count={refused.length} onshow={() => void showRefused()} /></div>
    {#if loaded && info.notes.length > 0}
      <PaneInfo id="cal-info" label={info.label} notes={info.notes} accent={info.accent} onsettings={onaccountserver} />
    {/if}
  </aside>
  <section class="main" aria-label="Calendar">
    <div class="nav">
      <button onclick={today} title="Go to today ({hint("today")})" disabled={loaded && calendars.length === 0}>Today</button>
      <button class="quiet icon-only" aria-label="Previous" title="Previous ({hint("periodPrevious")})" onclick={() => go(-1)}
        ><span class="flip"><Icon name="chevronRight" /></span></button
      >
      <button class="quiet icon-only" aria-label="Next" title="Next ({hint("periodNext")})" onclick={() => go(1)}
        ><Icon name="chevronRight" /></button
      >
      <h2>{heading}</h2>
      <span class="zone" title="Times are shown in {ZONE}">{zoneLabel}</span>
    </div>
    <RefusedNotice
      items={refused}
      module="calendar"
      accountName={refusedAccount}
      onopen={(r) => r.objectId !== null && void showEvent(r.objectId, null)}
      ondismiss={(r) => dismissRefused(r.id, r.accountId)}
      ondismissall={() => void refusedPim.dismissAll(bridge, refused).catch((e: unknown) => (notice = String(e)))}
    />
    {#if notice}
      <p class="notice" role="status">{notice} <button class="link" onclick={() => (notice = null)}>Dismiss</button></p>
    {/if}
    {#if error}
      <p class="error" role="alert">{error}</p>
    {/if}
    <div class="view">
      {#if loaded && calendars.length === 0}
        <EmptyState
          icon="calendar"
          title="No calendars yet"
          text="The servers of your accounts don't offer calendars. Calendars appear here from any account whose server has them, for example a JMAP server, next to your mail."
        >
          {#if onaddaccount}<button class="primary" onclick={onaddaccount}>Add an account…</button>{/if}
        </EmptyState>
      {:else if view === "month"}
        <MonthGrid
          {days}
          month={anchor.getMonth()}
          occurrences={visible}
          {now}
          selectedKey={selected ? keyOf(selected) : null}
          {keyOf}
          {styleOf}
          weekNumbers={prefs.weekNumbers}
          onselect={select}
          onopen={edit}
          onmenu={openEventMenu}
          onday={(d) => {
            anchor = d;
            setView("day");
          }}
          oncreate={(d) => {
            const s = new Date(d);
            s.setHours(9);
            newEvent(s, new Date(s.getTime() + 30 * 60_000));
          }}
          canMove={mayWrite}
          canCopy={quickCalendars.length > 0}
          readOnlyName={calendarName}
          {quickCalendars}
          {quickCalendarId}
          onmove={moved}
          oncopy={copied}
          onquickcreate={quickCreate}
          onmorecreate={(start, end, title, calendarId, allDay) => newEvent(start, end, allDay, title, calendarId)}
          onnewmeeting={newMeeting}
        />
      {:else}
        {#key view}
          <TimeGrid
            {days}
            occurrences={visible}
            {now}
            workHours={prefs.workHours}
            selectedKey={selected ? keyOf(selected) : null}
            {keyOf}
            {styleOf}
            accountOf={eventAccount}
            canMove={mayWrite}
            canCopy={quickCalendars.length > 0}
            readOnlyName={calendarName}
            {quickCalendars}
            {quickCalendarId}
            onselect={select}
            onopen={edit}
            onmenu={openEventMenu}
            oncreate={newEvent}
            onmove={moved}
            oncopy={copied}
            onresize={resized}
            onquickcreate={quickCreate}
            onnewmeeting={newMeeting}
          />
        {/key}
      {/if}
    </div>
  </section>
</div>

{#if popover}
  <EventPopover
    {calendar}
    occurrence={popover.o}
    anchor={popover.anchor}
    calendarName={several ? `${calendarName(popover.o)} · ${accountOf(popover.o.calendarIds[0])?.name ?? ""}` : calendarName(popover.o)}
    colourStyle={styleOf(popover.o)}
    onedit={() => popover && edit(popover.o)}
    ondelete={() => popover && remove(popover.o)}
    onclose={() => (popover = null)}
    ondismissrefused={dismissRefused}
  />
{/if}

{#if shareCalendar}
  <ShareDialog
    {bridge}
    kind="calendar"
    id={shareCalendar.id}
    accountId={accountOf(shareCalendar.id)?.id ?? 0}
    name={shareCalendar.name}
    onclose={() => {
      shareCalendar = null;
      void refresh();
    }}
  />
{/if}
{#if eventMenu}
  <ContextMenu x={eventMenu.x} y={eventMenu.y} label="Event actions" items={eventMenuItems} onclose={() => (eventMenu = null)} />
{/if}
{#if subscriptionMenu}
  {@const m = subscriptionMenu}
  <ContextMenu x={m.x} y={m.y} label="Actions for {m.account.name}" items={subscriptionItems(m.account)} onclose={() => (subscriptionMenu = null)} />
{/if}
{#if addMenu}
  <ContextMenu
    x={addMenu.x}
    y={addMenu.y}
    label="Add calendar"
    items={[{ label: "Subscribe from web…", onselect: () => ((addMenu = null), (subscribing = true)) }]}
    onclose={() => (addMenu = null)}
  />
{/if}
{#if subscribing}
  <SubscribeForm
    {bridge}
    dialog
    onadded={(a) => {
      subscribing = false;
      notice = `Subscribed to ${a.name}.`;
      void refresh();
    }}
    oncancel={() => (subscribing = false)}
  />
{/if}
{#if creatingFor && creatingFor.account.host}
  {@const g = creatingFor}
  <CreateCollectionDialog
    kind="calendar"
    accountName={groupHead(g.account, accounts).name}
    host={g.account.host ?? ""}
    accountColour={headColour(g.account)}
    colour={nextColour(
      SWATCHES.map((s) => s.hex),
      calendars.map((c) => c.color),
    )}
    oncreate={(name, colour) => createCalendar(g, name, colour)}
    oncancel={() => (creatingFor = null)}
  />
{/if}
{#if colourMenu}
  {@const m = colourMenu}
  <CalendarColourMenu
    calendar={m.c}
    current={calendars.find((x) => x.id === m.c.id)?.color ?? null}
    anchor={m.anchor}
    onpick={(hex) => void chooseColour(m.c, hex)}
    onclose={() => (colourMenu = null)}
  />
{/if}

{#if asking}
  <ScopeDialog
    action={asking.action}
    title={asking.o.title}
    day={new Date(asking.o.start).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}
    onchoose={chosen}
    oncancel={() => (asking = null)}
  />
{/if}

{#if notifying}
  {@const n = notifying}
  <NotifyDialog
    action={n.action}
    title={n.title}
    attendees={n.attendees}
    change={n.change}
    onchoose={(notify) => {
      // Taken before the dialog closes: `n` follows `notifying`.
      const run = n.run;
      notifying = null;
      void run(notify);
    }}
    oncancel={() => {
      notifying = null;
      void refresh();
    }}
  />
{/if}

{#if editor}
  {@const ed = editor}
  <EventEditor
    {bridge}
    {calendar}
    workHours={prefs.workHours}
    {...editorAccounts(ed.event, ed.initial.calendarId)}
    {styleOfCalendar}
    onchoosecalendar={onchoosecalendar}
    event={ed.event}
    scope={ed.scope}
    initial={ed.initial}
    viewerZone={ZONE}
    onsaved={() => {
      editor = null;
      void refresh();
    }}
    ondelete={ed.event
      ? () => {
          const o = occurrences.find((x) => x.eventId === ed.event?.eventId && (x.recurrenceId === ed.event?.recurrenceId || !x.recurring));
          editor = null;
          if (o) remove(o);
          else if (ed.event) deleteEvent(ed.event.eventId, ed.event.recurrenceId, ed.scope, ed.event.title);
        }
      : null}
    oncancel={() => (editor = null)}
  />
{/if}

<style>
  .calendar {
    display: grid;
    grid-template-columns: var(--folders-w) 1fr;
    /* The space under the command bar, as Mail's panes and Contacts take it. */
    flex: 1;
    min-height: 0;
  }
  .side {
    display: flex;
    flex-direction: column;
    background: var(--pane-folders);
    border-right: 1px solid var(--line);
    overflow: auto;
    min-height: 0;
  }
  .couldnt {
    /* At the bottom of the column, as the Mail folder pane's row (card ux-87). */
    margin-top: auto;
  }
  .list {
    padding: 0 var(--space-4) var(--space-4);
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  /* An account header (D50): the same form as the folder pane's: bar, name, address, chevron. */
  .group {
    position: relative;
    display: flex;
    align-items: center;
    /* Left after the colour bar, as Mail's folder pane; the standard button centres. */
    justify-content: flex-start;
    gap: var(--space-2);
    width: 100%;
    min-height: 32px;
    margin-top: var(--space-3);
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    box-shadow: none;
    color: var(--text);
    font-weight: var(--weight-strong);
    text-align: left;
  }
  .group:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .group.linked,
  .cal.linked {
    margin-left: 14px;
  }
  .group.coloured::before {
    content: "";
    position: absolute;
    left: -2px;
    top: 8px;
    bottom: 8px;
    width: 3px;
    border-radius: 2px;
    background: var(--acct);
  }
  .chevron {
    display: inline-flex;
    color: var(--text-tertiary);
    transition: transform var(--duration-fast) var(--ease);
  }
  .chevron.open {
    transform: rotate(90deg);
  }
  .acct-name {
    flex: none;
    max-width: 60%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cal {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--nav-row-h);
    font-size: var(--text-md);
    color: var(--text-secondary);
  }
  .pick {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: inherit;
  }
  .more {
    flex: none;
    width: var(--control-h-sm);
    height: var(--control-h-sm);
    padding: 0;
    display: grid;
    place-items: center;
    opacity: 0;
  }
  .cal:hover .more,
  .more:focus-visible {
    opacity: 1;
  }
  .cal input {
    accent-color: var(--c);
    width: 16px;
    height: 16px;
    margin: 0;
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ro {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
  .ro :global(svg) {
    display: block;
  }
  .add-calendar {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-3);
    font-size: var(--text-md);
  }
  .main {
    display: grid;
    grid-template-rows: auto auto auto auto 1fr;
    min-height: 0;
    min-width: 0;
    background: var(--surface);
  }
  .nav {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-5);
    border-bottom: 1px solid var(--line);
  }
  .nav h2 {
    flex: 1;
    margin: 0 0 0 var(--space-3);
    font-size: var(--text-lg);
    font-weight: var(--weight-strong);
  }
  .icon-only {
    width: var(--control-h);
    padding: 0;
    display: grid;
    place-items: center;
  }
  .flip {
    display: inline-flex;
    transform: scaleX(-1);
  }
  .zone {
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
  .notice,
  .error {
    margin: var(--space-3) var(--space-5) 0;
    font-size: var(--text-md);
  }
  .view {
    /* The last row, which takes the rest of the height, whether or not the
       notice and error rows above it are shown (ux-01). */
    grid-row: 5;
    min-height: 0;
    overflow: hidden;
  }
  .shared-pill {
    margin-left: var(--space-2);
    padding: 0 var(--space-2);
    border-radius: 999px;
    background: var(--surface-sunken);
    color: var(--text-secondary);
    font-size: 11px;
  }
  /* The first refresh of a CalDAV account, or its sign-in failure (card p5-15, cal-calendars-dav). */
  .dav-st {
    display: flex;
    gap: 6px;
    align-items: center;
    padding: 0 8px 4px 22px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    background: none;
    border: 0;
    text-align: left;
  }
  .dav-st.err {
    color: var(--danger);
    cursor: pointer;
    text-decoration: underline;
  }
</style>
