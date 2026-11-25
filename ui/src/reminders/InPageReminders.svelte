<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import type { CoreBridge } from "../bridge";
  import Icon from "../lib/Icon.svelte";
  import Switch from "../lib/Switch.svelte";
  import RemindersApp from "./RemindersApp.svelte";
  import {
    CHECK_MS,
    MAX_NOTIFICATIONS,
    notificationOf,
    notifyState,
    readOptIn,
    tabTitle,
    takeFresh,
    writeOptIn,
  } from "./inpage";

  /**
   * Reminders in the web client: there is no Reminders window and nothing
   * runs when the tab is closed, so the page asks the core which alerts are
   * due every few seconds while it is open and shows a panel when a new one
   * appears. Browser notifications are off until the user turns them on, and
   * are shown only while the tab is in the background. See "P4: reminders in
   * the web client" in docs/02-architecture.md.
   */
  let { bridge, onopen }: { bridge: CoreBridge; onopen?: () => void } = $props();

  let open = $state(false);
  let count = $state(0);
  const announced = new Set<string>();
  const baseTitle = document.title;

  const supported = typeof Notification !== "undefined";
  let permission = $state<NotificationPermission | null>(supported ? Notification.permission : null);
  let optIn = $state(readOptIn(safeStorage()));
  const notify = $derived(notifyState(permission, optIn));

  function safeStorage(): Storage | undefined {
    try {
      return window.localStorage;
    } catch {
      return undefined;
    }
  }

  async function check() {
    try {
      const list = await bridge.calendar.reminders.list();
      count = list.length;
      document.title = tabTitle(baseTitle, count);
      const fresh = takeFresh(list, announced);
      if (list.length === 0) open = false;
      if (fresh.length === 0) return;
      open = true;
      if (notify === "on" && document.visibilityState !== "visible") {
        const now = Date.now();
        for (const r of fresh.slice(0, MAX_NOTIFICATIONS)) {
          const { title, body, tag } = notificationOf(r, now);
          const n = new Notification(title, { body, tag });
          n.onclick = () => {
            window.focus();
            open = true;
            n.close();
          };
        }
      }
    } catch {
      // The next check tries again; a reminder panel must never raise an error of its own.
    }
  }

  async function turnOn(on: boolean) {
    if (!supported) return;
    if (on && Notification.permission !== "granted") {
      // The request has to come from the click that turned the switch on.
      permission = await Notification.requestPermission();
    }
    optIn = on && permission === "granted";
    writeOptIn(safeStorage(), optIn);
  }

  let stops: (() => void)[] = [];
  let timer: ReturnType<typeof setInterval> | undefined;
  const wake = () => void check();
  onMount(async () => {
    const r = bridge.calendar.reminders;
    stops = [
      await r.onChanged(wake),
      ...(r.onShow ? [await r.onShow(() => ((open = true), onopen?.()))] : []),
    ];
    timer = setInterval(wake, CHECK_MS);
    document.addEventListener("visibilitychange", wake);
    await check();
  });
  onDestroy(() => {
    for (const stop of stops) stop();
    clearInterval(timer);
    document.removeEventListener("visibilitychange", wake);
    document.title = baseTitle;
  });
</script>

{#if open && count > 0}
  <div class="panel" role="dialog" aria-label="Reminders">
    <header>
      <span class="title">{count === 1 ? "1 Reminder" : `${count} Reminders`}</span>
      <button class="close" aria-label="Close reminders" title="Close" onclick={() => (open = false)}>
        <Icon name="close" size={16} />
      </button>
    </header>
    <RemindersApp embedded onempty={() => (open = false)} />
    <footer>
      {#if notify === "unsupported"}
        <p>This browser cannot show notifications. Reminders appear here while nomailer is open.</p>
      {:else if notify === "blocked"}
        <p>
          Notifications are blocked for this site. Allow them in the browser's site settings to be told
          while this tab is in the background.
        </p>
      {:else}
        <label class="notify">
          <span>Notify me when this tab is in the background</span>
          <Switch checked={notify === "on"} label="Browser notifications for reminders" onchange={(on) => void turnOn(on)} />
        </label>
        <p>
          Reminders appear only while nomailer is open in a browser tab. A tab that is closed, or asleep in the
          background, cannot remind you.
        </p>
      {/if}
    </footer>
  </div>
{/if}

<style>
  .panel {
    position: fixed;
    top: calc(var(--titlebar-h) + var(--space-3));
    right: var(--space-5);
    z-index: 32;
    width: min(440px, calc(100vw - 2 * var(--space-5)));
    display: flex;
    flex-direction: column;
    background: var(--surface);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-3) var(--space-3) var(--space-3) var(--space-5);
    background: var(--rail);
    border-bottom: 1px solid var(--line);
  }
  .title {
    font-weight: var(--weight-strong);
  }
  .close {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: inherit;
    cursor: pointer;
  }
  .close:hover {
    background: var(--surface-hover);
  }
  footer {
    padding: var(--space-3) var(--space-5);
    border-top: 1px solid var(--line);
    background: var(--pane-folders);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  footer p {
    margin: var(--space-2) 0 0;
  }
  footer p:first-child {
    margin-top: 0;
  }
  .notify {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    color: var(--text);
  }
</style>
