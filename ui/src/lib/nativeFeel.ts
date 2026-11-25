/**
 * Native window behaviour for the desktop shell (card p2-new-01; see
 * "Native window behaviour" in docs/02-architecture.md and
 * docs/06-design-system.md).
 *
 * The shell filters the webview's own context menu and refuses navigation
 * (`apps/desktop/src/native.rs`). This module is the UI's half, so that the
 * behaviour holds even when the shell's part is missing on a platform:
 *
 * - right-click on UI chrome shows nothing, unless a component opened its
 *   own menu; text fields and selected text keep the platform's (filtered)
 *   editing menu;
 * - images and links of the UI cannot be dragged out of the window;
 * - a file dropped where nothing accepts it is ignored instead of replacing
 *   the page;
 * - keys a browser uses for reload, history and developer tools do nothing,
 *   except the developer tools shortcut, which asks the shell to open them
 *   (debug builds only; the shell refuses in release builds).
 *
 * It uses no Tauri API (invariant 4): the shell is reached through the
 * callback the caller passes, which goes through the bridge.
 */

/** What the element under the pointer is, for the context menu decision. */
export interface MenuTarget {
  /** A text field, text area or editable region. */
  editable: boolean;
  /** Text is selected and the pointer is on it. */
  onSelection: boolean;
}

/** "platform" lets the webview's own (filtered) menu open; "none" shows nothing. */
export type MenuDecision = "platform" | "none";

/**
 * Decides the context menu for a right-click that no component handled.
 * Components that show their own menu call `preventDefault` first and are
 * never asked.
 */
export function contextMenuFor(target: MenuTarget): MenuDecision {
  return target.editable || target.onSelection ? "platform" : "none";
}

/** The parts of a keyboard event the key decisions read. */
export interface Keys {
  key: string;
  code: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/** Option+Cmd+I on macOS, Ctrl+Shift+I elsewhere. */
export function isDevtoolsKey(e: Keys, mac: boolean): boolean {
  if (e.code !== "KeyI") return false;
  return mac
    ? e.metaKey && e.altKey && !e.ctrlKey && !e.shiftKey
    : e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey;
}

/**
 * Keys a browser uses for reload, history or its own tools that the app
 * never binds. Cmd+R, Cmd+Shift+R and Alt+Left are the app's own shortcuts
 * (Reply, Reply all, previous period) and are deliberately not listed.
 */
export function isBrowserKey(e: Keys): boolean {
  if (["F5", "F12", "BrowserBack", "BrowserForward", "BrowserRefresh", "BrowserHome"].includes(e.key)) {
    return true;
  }
  return false;
}

/** Whether a drag carries files from outside the app. */
export function carriesFiles(types: readonly string[]): boolean {
  return types.includes("Files");
}

const EDITABLE =
  'input:not([type="checkbox"], [type="radio"], [type="button"], [type="submit"], [type="reset"], [type="range"], [type="color"], [type="file"]), textarea, [contenteditable]:not([contenteditable="false"])';

function elementOf(target: EventTarget | null): Element | null {
  if (typeof Node === "undefined") return null; // no DOM (unit tests)
  if (target instanceof Element) return target;
  if (target instanceof Node) return target.parentElement;
  return null;
}

function describe(target: EventTarget | null, selection: Selection | null): MenuTarget {
  const element = elementOf(target);
  const editable = element?.closest(EDITABLE) != null;
  let onSelection = false;
  if (element && selection && !selection.isCollapsed && selection.toString().trim() !== "") {
    for (let i = 0; i < selection.rangeCount; i++) {
      if (selection.getRangeAt(i).intersectsNode(element)) onSelection = true;
    }
  }
  return { editable, onSelection };
}

/** Options for {@link installNativeFeel}. */
export interface NativeFeelOptions {
  mac: boolean;
  /** Asks the shell to open the developer tools; it refuses in release builds. */
  openDevtools: () => void;
}

/**
 * Installs the behaviour on a window and marks its root element with
 * `data-native`, which the styles in `app.css` read.
 */
export function installNativeFeel(win: Window, options: NativeFeelOptions): void {
  win.document.documentElement.dataset.native = "";

  // Bubble phase on the window: components that open their own menu, or
  // accept a drop, have already handled the event.
  win.addEventListener("contextmenu", (e) => {
    if (e.defaultPrevented) return;
    if (contextMenuFor(describe(e.target, win.getSelection())) === "none") e.preventDefault();
  });

  win.addEventListener(
    "keydown",
    (e) => {
      if (isDevtoolsKey(e, options.mac)) {
        e.preventDefault();
        options.openDevtools();
      } else if (isBrowserKey(e)) {
        e.preventDefault();
      }
    },
    true,
  );

  // Images and links of the UI stay in the window. Inside an editor an
  // image may still be moved.
  win.addEventListener(
    "dragstart",
    (e) => {
      const element = elementOf(e.target);
      if (!element || element.closest('[draggable="true"]') || element.closest(EDITABLE)) return;
      if (element.closest("img, a")) e.preventDefault();
    },
    true,
  );

  const ignoreStrayFiles = (e: DragEvent) => {
    if (e.defaultPrevented || !e.dataTransfer || !carriesFiles(Array.from(e.dataTransfer.types))) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "none";
  };
  win.addEventListener("dragover", ignoreStrayFiles);
  win.addEventListener("drop", ignoreStrayFiles);
}
