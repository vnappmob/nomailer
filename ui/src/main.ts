import { mount } from "svelte";
import App from "./App.svelte";
import ComposerApp from "./composer/ComposerApp.svelte";
import MessageApp from "./message/MessageApp.svelte";
import RemindersApp from "./reminders/RemindersApp.svelte";
import SettingsApp from "./settings/SettingsApp.svelte";
import { watchAppearance } from "./lib/prefs";
import { installNativeFeel } from "./lib/nativeFeel";
import { IS_MAC } from "./lib/shortcuts";
import { watchTabReach } from "./lib/tabReach";
import { getBridge } from "./bridge";
import { installErrorLog } from "./lib/errorLog";
import { removeSplashNow } from "./lib/splash";
import { setWeekStart } from "./calendar/dates";
import { loadCalendarPrefs } from "./calendar/prefs";
import "./app.css";

const target = document.getElementById("app");
if (!target) {
  throw new Error("Missing #app element in index.html");
}

// The theme and density are set before the first paint.
watchAppearance();

// Every date picker of the window starts its weeks on the chosen day (card p4-22).
setWeekStart(loadCalendarPrefs(() => localStorage).weekStart);

// Every desktop window behaves like an application window, not a web page
// (card p2-new-01). The web client keeps the browser's behaviour.
if (import.meta.env.MODE !== "web") {
  installNativeFeel(window, {
    mac: IS_MAC,
    openDevtools: () => {
      void getBridge()
        .then((b) => b.openDevtools())
        .catch(() => undefined);
    },
  });
}

// Uncaught errors of every window reach the log, and so the problem report
// (card p2-41). Installed before anything is mounted.
installErrorLog(window, (line) => {
  void getBridge()
    .then((b) => b.logUiError(line))
    .catch(() => undefined);
});

// Tab reaches every button and link, also where WebKit would skip them
// because the system's full keyboard access is off (ux-03).
watchTabReach(document.body);

// The desktop shell opens the Settings window on the same page with
// `?window=settings`; see "Settings window" in docs/06-design-system.md.
// The Reminders window loads it with `?window=reminders`, and a composer
// window with `?window=composer&draft=<id>`, a message window with
// `?window=message&email=<id>`.
const windowName = new URLSearchParams(window.location.search).get("window");

// The launch splash in `index.html` belongs to the main window. The other
// windows load the same page, so they drop it before anything is drawn; the
// choice is made here, not in the page, because the content security policy
// allows no inline script.
if (windowName !== null) removeSplashNow();

export default windowName === "settings"
  ? mount(SettingsApp, { target })
  : windowName === "reminders"
    ? mount(RemindersApp, { target })
    : windowName === "composer"
      ? mount(ComposerApp, { target })
      : windowName === "message"
        ? mount(MessageApp, { target })
        : mount(App, { target });
