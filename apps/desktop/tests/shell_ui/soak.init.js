// Memory soak of the UI (card perf-11): bigger synthetic data than the
// other scenarios and `window.soak.chunk(n)`, which repeats a round of
// heavy use n times. Synthetic data only; DOM calls only, nothing reaches the screen.
(() => {
  const NOW = Math.floor(Date.now() / 1000);
  const FOLDERS = [
    [1, "Inbox", "inbox"],
    [2, "Drafts", "drafts"],
    [3, "Sent", "sent"],
    [4, "Archive", "archive"],
    [5, "Trash", "trash"],
    [6, "Projects", null],
  ];
  const PER = 400;
  const VARIANTS = 24;
  const words = ["invoice", "meeting", "report", "lunch", "update", "review", "plan"];
  const row = (box, i) => ({
    id: box * 10000 + i,
    subject: `${words[i % 7]} ${i} for the ${box} folder`,
    from: [{ name: `Sender ${i % 60}`, email: `sender${i % 60}@example.test` }],
    receivedAt: NOW - i * 900,
    unread: i % 3 === 0,
    flagged: i % 11 === 0,
    preview: `The ${words[i % 7]} is on the usual page, message ${i}.`,
    hasAttachment: i % 9 === 0,
    count: 1,
    unreadCount: i % 3 === 0 ? 1 : 0,
  });
  const page = (box, offset, limit) => {
    const b = Number(box);
    if (!FOLDERS.some((f) => f[0] === b)) return [];
    const out = [];
    for (let i = Number(offset); i < Math.min(PER, Number(offset) + Number(limit || PER)); i++) out.push(row(b, i));
    return out;
  };
  // Pictures drawn once, as PNG data: a gradient with noise, about 20 KB each.
  const pictures = [];
  const picture = (n) => {
    if (!pictures[n]) {
      const c = document.createElement("canvas");
      c.width = 320;
      c.height = 200;
      const g = c.getContext("2d");
      const grad = g.createLinearGradient(0, 0, 320, 200);
      grad.addColorStop(0, `hsl(${(n * 37) % 360} 70% 50%)`);
      grad.addColorStop(1, `hsl(${(n * 37 + 120) % 360} 70% 40%)`);
      g.fillStyle = grad;
      g.fillRect(0, 0, 320, 200);
      for (let k = 0; k < 400; k++) {
        g.fillStyle = `rgba(255,255,255,${(k % 10) / 20})`;
        g.fillRect((k * 53 + n * 7) % 320, (k * 29) % 200, 6, 6);
      }
      pictures[n] = c.toDataURL("image/png");
    }
    return pictures[n];
  };
  const body = (id) => {
    const v = id % VARIANTS;
    const paragraphs = 8 + v * 14;
    let html = "";
    for (let p = 0; p < paragraphs; p++) {
      html += `<p style="color:#333">Paragraph ${p} of message ${id}: the ${words[(id + p) % 7]} is on the <a href="https://example.test/${p}">usual page</a>.</p>`;
    }
    html += `<img alt="picture ${v}" src="${picture(v % 8)}" width="320" height="200">`;
    html += `<table border="1"><tr><td>cell ${id}</td><td>${"x".repeat(40)}</td></tr></table>`;
    if (v % 3 === 0) html += `<img alt="remote" src="https://images.example.test/${id}.png">`;
    return `<!doctype html><html><head><style>p { margin: 0 0 6px } td { padding: 4px }</style></head><body>${html}</body></html>`;
  };
  const message = (id) => {
    const box = Math.floor(Number(id) / 10000);
    const i = Number(id) % 10000;
    const r = row(box, i);
    return {
      subject: r.subject,
      from: r.from,
      to: [{ name: "Pilot", email: "pilot@example.test" }],
      cc: [],
      date: r.receivedAt,
      text: r.preview,
      html: body(Number(id)),
      blockedRemote: Number(id) % 3 === 0 ? 1 : 0,
      remotePolicy: "ask",
      attachments: [],
    };
  };
  const events = (from, until) => {
    // About 150 events in any window of five weeks: a few a day, some long.
    const out = [];
    const day = 86400000;
    for (let t = Math.floor(from / day) * day; t < until; t += day) {
      const n = (t / day) % 4;
      for (let k = 0; k < n + 1; k++) {
        const start = t + (8 + k * 2) * 3600000;
        out.push({
          eventId: Math.floor(t / day) * 10 + k,
          recurrenceId: null,
          start,
          end: start + (1 + (k % 2)) * 3600000,
          allDay: false,
          title: `Synthetic event ${Math.floor(t / day)}.${k}`,
          location: k % 2 ? "Room 2" : null,
          calendarIds: [1],
          recurring: false,
          myStatus: null,
          status: null,
          pending: false,
        });
      }
    }
    return out;
  };
  const contacts = Array.from({ length: window.__soakContactRows ?? 600 }, (_, i) => ({
    id: 1000 + i,
    name: `Contact ${String(i).padStart(3, "0")} Example`,
    given: `Contact${i}`,
    surname: "Example",
    subtitle: `contact${i}@example.test`,
  }));
  // The desktop app composes in a window of its own; the web client composes in a panel of the main page ("docked"), which is measured only on request.
  const only = window.__soakOnly ? String(window.__soakOnly).split(",") : null;
  const on = (a) => (only ? only.includes(a) : a !== "docked");
  window.__nomailerStubProps = { hasComposerWindow: !on("docked") };
  window.__nomailerStubOverrides = {
    listMailboxes: FOLDERS.map(([id, name, role]) => ({ id, name, role, parentId: null, total: PER, unread: Math.ceil(PER / 3), listComplete: true })),
    listConversations: page,
    listEmails: page,
    listConversation: (id) => [row(Math.floor(Number(id) / 10000), Number(id) % 10000)],
    loadMessage: message,
    searchLocal: (_a, text) => page(1, 0, 60).filter((r) => r.subject.includes(String(text).toLowerCase()) || true),
    searchLocalIn: () => page(1, 0, 60),
    searchServer: () => [],
    "calendar.listOccurrences": (_a, from, until) => events(from, until),
    listContacts: (_a, _b, query) => {
      const q = String(query || "").toLowerCase();
      return contacts.filter((c) => c.name.toLowerCase().includes(q));
    },
  };

  const hasFolder = (id) => qa.q(`#pane-folders [data-folder='${id}'] .name`);
  const settle = (ms) => qa.sleep(ms);
  /** Waits for `fn` but gives up quietly after `ms`: a missed wait is not a failure of the soak. */
  const tryWait = async (fn, ms = 1500) => {
    try {
      return await qa.wait(fn, "", ms);
    } catch (_) {
      return null;
    }
  };
  const railButton = (name) => qa.all("nav.rail button").find((b) => qa.name(b).endsWith(name));
  const stats = { rendered: 0, rounds: 0, opened: 0, composed: 0, searched: 0, modules: 0, folders: 0 };

  // NOMAILER_SOAK_ONLY=open,modules,calendar,contacts,composer,docked,search limits the activities (to find what grows; calendar and contacts visit one module each).

  // Weak references to what a round creates and the app should let go of;
  // after a collection `alive()` says how many are still held.
  const tracked = { composer: [], frame: [], to: [], calendar: [], contacts: [], bars: [], barButtons: [] };
  const seen = new WeakSet();
  const track = (kind, el) => {
    if (el && !seen.has(el)) {
      seen.add(el);
      tracked[kind].push(new WeakRef(el));
    }
  };

  async function round(i) {
    const mailFolders = [1, 3, 4, 6, 5];
    // Switch folders.
    const f = mailFolders[i % mailFolders.length];
    if (only && !only.includes("open") && (only.includes("hop") || only.includes("control"))) {
      stats.folders++;
    } else {
    await qa.wait(() => hasFolder(f), `folder ${f}`);
    hasFolder(f).click();
    await qa.wait(() => qa.all("button.row").length > 0, "rows");
    }
    stats.folders++;
    if (on("open")) {
    // Open a message (different ones; a third carry a remote image).
    const rows = qa.all("button.row");
    const target = rows[(i * 7) % Math.min(rows.length, 120)];
    const before = qa.calls("loadMessage").length;
    target.click();
    await tryWait(() => qa.calls("loadMessage").length > before, 2000);
    const frame = qa.q("iframe.body");
    track("frame", frame);
    if (frame) await tryWait(() => frame.contentDocument && frame.contentDocument.readyState === "complete" && frame.contentDocument.body && frame.contentDocument.body.childElementCount > 0, 2000);
    await settle(20);
    stats.opened++;
    if (qa.q("iframe.body") && qa.q("iframe.body").contentDocument && qa.q("iframe.body").contentDocument.body.childElementCount > 0) stats.rendered++;
    }
    // Mail, Calendar, Contacts, Mail.
    // `control` builds and removes a page-sized tree with no app code, to see what WebKit does on its own in a hidden window.
    if (on("control")) {
      const root = document.createElement("div");
      for (let k = 0; k < 600; k++) {
        const s = document.createElement("div");
        s.style.cssText = "display:flex;padding:2px;border:1px solid #ccc";
        s.innerHTML = `<span>Row ${k}</span><span style="color:#555">preview ${k}</span><button>go</button>`;
        s.addEventListener("click", () => {});
        root.appendChild(s);
      }
      document.body.appendChild(root);
      await settle(60);
      root.remove();
      stats.modules++;
    }
    // `hop` alternates Calendar and Contacts and never returns to Mail (to tell the module's own cost from the return to the list).
    if (on("hop")) {
      const b = await qa.wait(() => railButton(i % 2 === 0 ? "Calendar" : "Contacts"), "rail hop");
      b.click();
      await settle(120);
      for (const bar of qa.all("[role=toolbar]")) {
        track("bars", bar);
        for (const b of qa.all("button", bar)) track("barButtons", b);
      }
      stats.modules++;
    }
    const visits = ["modules", "calendar", "contacts"].filter(on);
    if (visits.length > 0 && (only !== null || i % 4 === 0)) {
      const tour = visits.includes("modules") ? ["Calendar", "Contacts"] : [visits.includes("calendar") ? "Calendar" : "Contacts"];
      for (const m of [...tour, "Mail"]) {
        const b = await qa.wait(() => railButton(m), `rail ${m}`);
        b.click();
        await settle(m === "Mail" ? 60 : 120);
        if (m === "Calendar") track("calendar", qa.q(".calendar"));
        if (m === "Contacts") track("contacts", qa.q("[class*=contact]"));
      }
      await qa.wait(() => hasFolder(1), "the mail module back");
      stats.modules++;
    }
    // The composer, with some typing.
    if (on("composer") && (only !== null || i % 5 === 0)) {
      // The app asks the shell for a window; the stub answers at once.
      const nm = await qa.wait(() => qa.button("New message"), "New message");
      nm.click();
      await settle(60);
      stats.composed++;
    }
    if (on("docked") && (only !== null || i % 5 === 0)) {
      const compose = await qa.wait(() => qa.button("New message"), "New message");
      compose.click();
      const to = await qa.wait(() => qa.q("input[id^=compose-][id$=-to]"), "the composer's To");
      qa.type(to, `person${i}@example.test`);
      to.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      const subject = await qa.wait(() => qa.q("input[id^=compose-][id$=-subject]"), "the subject");
      qa.type(subject, `Soak ${i}`);
      const editor = await qa.wait(() => qa.q(".ProseMirror"), "the editor");
      track("composer", editor);
      track("to", to);
      editor.focus();
      document.execCommand("insertText", false, `Some typed text for round ${i}. `.repeat(6));
      await settle(40);
      const close = await qa.wait(() => qa.button("Save and close"), "Save and close");
      close.click();
      await tryWait(() => !qa.q(".ProseMirror"), 3000);
      stats.composed++;
    }
    // Search and clear.
    if (on("search") && (only !== null || i % 3 === 0)) {
      const box = await qa.wait(() => qa.q("input[type=search]"), "the search box");
      qa.type(box, words[i % 7]);
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      await settle(350);
      qa.type(box, "");
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      await settle(60);
      stats.searched++;
    }
  }

  // Counts listeners that are added and not removed, by target and type, to find what a module leaves behind.
  const live = new Map();
  const everyEntry = [];
  // Opt-in (token `listeners`): the records it keeps hold the listeners' closures and so keep detached elements alive, which looks like a leak in the app.
  if (only?.includes("listeners")) {
    const entries = new WeakMap();
    const add = EventTarget.prototype.addEventListener;
    const remove = EventTarget.prototype.removeEventListener;
    const label = (t) => (t === window ? "window" : t === document ? "document" : t instanceof Element ? `<${t.tagName.toLowerCase()}>` : t.constructor.name);
    const capture = (o) => (typeof o === "boolean" ? o : !!(o && o.capture));
    EventTarget.prototype.addEventListener = function (type, fn, opts) {
      if (fn) {
        let list = entries.get(this);
        if (!list) entries.set(this, (list = []));
        if (!list.some((e) => e.type === type && e.fn === fn && e.c === capture(opts))) {
          const entry = { type, fn, c: capture(opts), ref: new WeakRef(this), key: `${label(this)} ${type}`, dead: false };
          list.push(entry);
          everyEntry.push(entry);
        }
      }
      return add.call(this, type, fn, opts);
    };
    EventTarget.prototype.removeEventListener = function (type, fn, opts) {
      const list = entries.get(this);
      const at = list ? list.findIndex((e) => e.type === type && e.fn === fn && e.c === capture(opts)) : -1;
      if (at >= 0) {
        list[at].dead = true;
        list.splice(at, 1);
      }
      return remove.call(this, type, fn, opts);
    };
  }
  window.soak = {
    stats,
    alive() {
      const out = {};
      const held = new Map();
      for (let i = everyEntry.length - 1; i >= 0; i--) {
        const e = everyEntry[i];
        if (e.dead || e.ref.deref() === undefined) everyEntry.splice(i, 1);
        else held.set(e.key, (held.get(e.key) ?? 0) + 1);
      }
      out.listenersOnLiveTargets = [...held].sort((a, b) => b[1] - a[1]).slice(0, 12).map(([k, n]) => `${k}=${n}`).join(" | ");
      for (const [k, list] of Object.entries(tracked)) out[k] = [list.length, list.filter((r) => r.deref() !== undefined).length];
      return out;
    },
    async chunk(n) {
      for (let k = 0; k < n; k++) {
        await round(stats.rounds++);
        // The stub keeps every call with its arguments (handlers close over components); drop them each round.
        if (window.__soakKeepCalls !== true) window.__nomailerStub.calls.length = 0;
      }
      // The harness's own records would grow with every call; the app's must not.
      window.__nomailerStub.calls.length = 0;
      qa.log.length = 0;
      qa.console.length = 0;
      qa.errors.length = 0;
      return { ...stats, listeners: window.__nomailerStub.listenerCount(), live: [...live].filter(([, n]) => n > 0).sort((a, b) => b[1] - a[1]).slice(0, 14).map(([k, n]) => `${k}=${n}`).join(" | "), dom: document.getElementsByTagName("*").length, frames: document.getElementsByTagName("iframe").length };
    },
  };
})();
