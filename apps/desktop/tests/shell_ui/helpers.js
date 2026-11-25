// Helpers for the scenarios of tests/shell_ui.rs, run before the UI loads.
// They act on the page through DOM calls only; nothing reaches the screen.
(() => {
  if (window !== window.top) return;
  const qa = {
    log: [],
    errors: [],
    csp: [],
    note(text) {
      qa.log.push(String(text));
    },
    sleep(ms) {
      return new Promise((r) => setTimeout(r, ms));
    },
    async wait(fn, what, ms = 5000) {
      const until = Date.now() + ms;
      for (;;) {
        let value;
        try {
          value = fn();
        } catch (_) {
          value = undefined;
        }
        if (value) return value;
        if (Date.now() > until) throw new Error(`timed out waiting for ${what}`);
        await qa.sleep(30);
      }
    },
    expect(ok, what) {
      if (!ok) throw new Error(what);
    },
    q(sel, root = document) {
      return root.querySelector(sel);
    },
    all(sel, root = document) {
      return [...root.querySelectorAll(sel)];
    },
    name(el) {
      return (el.getAttribute("aria-label") || el.textContent || "").replace(/\s+/g, " ").trim();
    },
    /** The first visible button (or role=button, menuitem, tab) whose accessible name matches. */
    button(name, root = document) {
      const match = (n) => (name instanceof RegExp ? name.test(n) : n === name);
      return qa
        .all("button, [role=button], [role=menuitem], [role=menuitemcheckbox], [role=tab], [role=option], a", root)
        .find((el) => match(qa.name(el)) && el.getClientRects().length > 0);
    },
    async press(name, root) {
      const el = await qa.wait(() => qa.button(name, root), `button ${name}`);
      el.click();
      return el;
    },
    /** The innermost visible element whose own text is exactly `text`. */
    byText(text, root = document) {
      const match = qa
        .all("*", root)
        .filter((e) => e.textContent.replace(/\s+/g, " ").trim() === text && e.getClientRects().length > 0);
      return match.find((e) => ![...e.children].some((c) => match.includes(c)));
    },
    /** A synthetic right-click on an element, as WebKit dispatches it. */
    rightClick(el) {
      const r = el.getBoundingClientRect();
      el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: r.x + 5, clientY: r.y + 5 }));
    },
    /** The open dialog whose accessible name is `name`. */
    dialog(name) {
      return qa.all("[role=dialog], [role=alertdialog], dialog[open]").find((d) => {
        const by = d.getAttribute("aria-labelledby");
        const label = d.getAttribute("aria-label") || (by && document.getElementById(by)?.textContent) || "";
        return label.replace(/\s+/g, " ").trim() === name;
      });
    },
    async waitDialog(name) {
      return qa.wait(() => qa.dialog(name), `the dialog ${name}`);
    },
    text(sel, root = document) {
      return qa.all(sel, root).map((e) => e.textContent.replace(/\s+/g, " ").trim());
    },
    calls(method) {
      return window.__nomailerStub.calls.filter((c) => c.method === method).map((c) => c.args);
    },
    async frame(sel, what) {
      const frame = await qa.wait(() => qa.q(sel), what || sel);
      return qa.wait(() => {
        const doc = frame.contentDocument;
        return doc && doc.readyState === "complete" && doc.body && doc.body.childElementCount > 0 && doc;
      }, `the document of ${what || sel}`);
    },
    key(key, opts = {}, target = document.activeElement || document.body) {
      target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...opts }));
    },
    type(el, value) {
      el.focus();
      el.value = value;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    },
  };
  window.qa = qa;
  // Each scenario starts from empty storage; the webview's store outlives a run.
  try {
    localStorage.clear();
    sessionStorage.clear();
  } catch (_) {}
  qa.console = [];
  for (const level of ["warn", "error"]) {
    const original = console[level].bind(console);
    console[level] = (...args) => {
      qa.console.push(`${level}: ${args.map(String).join(" ").slice(0, 200)}`);
      original(...args);
    };
  }
  window.addEventListener("error", (e) => qa.errors.push(String(e.message || e)));
  window.addEventListener("unhandledrejection", (e) => qa.errors.push(`unhandled: ${e.reason && (e.reason.message || e.reason)} after ${qa.log[qa.log.length - 1] || "start"} at ${String(e.reason && e.reason.stack || "").split("\n").slice(0, 4).join(" | ").slice(0, 400)}`));
  document.addEventListener("securitypolicyviolation", (e) =>
    qa.csp.push(`${e.effectiveDirective} ${e.blockedURI}`),
  );
})();
