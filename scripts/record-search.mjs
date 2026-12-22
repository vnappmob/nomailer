#!/usr/bin/env node
// Records the search shown on the website's home page (card rel-10): the app's own UI
// (`ui/dist`, with the desktop bridge) in headless Chrome, answered by the shell's own commands,
// the core and a SQLite store with 50,000 synthetic messages
// (`apps/desktop/src/search_recording_test.rs`, a release build). The search word is typed with
// real key events, and Chrome hands over each frame it draws with the time it was drawn, up to 60
// a second; the video shows every frame for as long as it was on screen. No cut, no change of
// speed, no window, no screen recording.
//
//   npm --prefix ui ci && npm --prefix ui run build
//   node scripts/record-search.mjs [out-dir]      (default: site/public/speed)
//
// It then checks the recording and fails, writing nothing, when
// - a list shown on screen is not what the store returned for the text typed at that moment, or
// - results took longer or shorter to appear with the capture than without it (medians more than
//   one frame apart), so the capture did not change the timing.
//
// Needs Google Chrome and ffmpeg (with libx264). Uses port 5232 on the loopback
// interface (`NOMAILER_RECORD_PORT`) and a temporary data directory, removed at the end.
// Chrome and not Playwright's WebKit, whose capture gives about 20 frames a second at half the
// resolution.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const { chromium } = createRequire(join(root, "ui", "package.json"))("@playwright/test");
const out = resolve(process.argv[2] ?? join(root, "site", "public", "speed"));
const port = process.env.NOMAILER_RECORD_PORT ?? "5232";
const version = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;

const WORD = "invoice";
/** Milliseconds before each key: an even hand at about 70 words a minute. */
const PACE = [900, 190, 160, 180, 150, 200, 170];
const HOLD = 3200;
const VIEW = { width: 760, height: 600 };
/** The app's narrow window, and its message list without the rail, for phones (in device pixels). */
const CUTS = {
  list: { x: 0, y: 0, w: 1520, h: 1200, width: 1280, height: 1010 },
  phone: { x: 128, y: 0, w: 960, h: 1040, width: 720, height: 780 },
};
const LIMIT_KB = { list: 400, phone: 200, poster: 80 };

/**
 * Runs in the page before the app: Tauri's IPC, over HTTP to the shell's commands. The few calls
 * that need a real window or a server get fixed answers; none of them concerns mail in the store.
 */
function ipc({ version }) {
  const fixed = {
    get_update_state: { version, channel: "stable", channels: ["stable"], configured: false },
    search_server: [],
    sync_account: { full: false, stored: 0, removed: 0 },
    account_quota: null,
    import_jobs: [],
    contact_photos: {},
    list_refused_pim_changes: [],
    set_menu_state: null,
    set_tray_status: null,
    set_read: null,
    window_ready: null,
  };
  const calls = (window.__calls = []);
  const other = (window.__unanswered = new Set());
  let next = 1;
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: () => next++,
    unregisterCallback: () => {},
    convertFileSrc: (path) => path,
    invoke: async (command, args) => {
      if (command.startsWith("plugin:")) return command.endsWith("|listen") ? next++ : null;
      if (command in fixed) return fixed[command];
      const asked = performance.now();
      const r = await fetch(`/ipc/${command}`, { method: "POST", body: JSON.stringify(args ?? {}) });
      const answer = await r.json();
      if (!r.ok) {
        other.add(`${command}: ${JSON.stringify(answer)}`);
        throw answer;
      }
      calls.push({ command, args, answer, asked, answered: performance.now(), store: Number(r.headers.get("x-took-ms")) });
      return answer;
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
}

/** Runs in the page: notes the keys, and what the field and the list show in every frame. */
function watch() {
  const seen = (window.__seen = []);
  const keys = (window.__keys = []);
  addEventListener("keydown", (e) => keys.push({ key: e.key, at: performance.now() }), true);
  let last = "";
  const look = () => {
    const field = document.querySelector('input[type="search"], [role="searchbox"]');
    const rows = [...document.querySelectorAll('[id^="row-"]')].map((r) => Number(r.id.slice(4)));
    const now = JSON.stringify([field?.value, rows]);
    if (now !== last) seen.push({ at: performance.now(), text: field?.value ?? "", rows });
    last = now;
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}

const isAnswer = (rows, ids) => rows.length > 0 && rows.every((id, k) => id === ids[k]);
const median = (list) => [...list].sort((a, b) => a - b)[list.length >> 1];

/** One search typed into a fresh page, with or without the capture. */
async function take(browser, colorScheme, capture) {
  const page = await browser.newPage({ viewport: VIEW, deviceScaleFactor: 2, colorScheme, locale: "en-US" });
  page.setDefaultTimeout(8000);
  const problems = [];
  page.on("pageerror", (e) => problems.push(e.message));
  await page.addInitScript(ipc, { version });
  await page.goto(`http://127.0.0.1:${port}/`);
  await page.locator('[id^="row-"]').first().waitFor();
  const field = page.getByRole("searchbox", { name: /^Search mail/ });
  await field.click();
  // The row of filters under the results is folded away with its own button first, for more of the list.
  await field.fill("plan");
  await page.getByRole("button", { name: "Search filters" }).click();
  await field.fill("");
  await field.focus();
  await page.evaluate(() => (window.__calls.length = 0));
  await page.mouse.move(2, VIEW.height - 2);
  await page.waitForTimeout(1200);
  await page.evaluate(watch);
  const frames = [];
  if (capture) {
    await page.screencast.start({
      onFrame: (f) => void frames.push({ at: f.timestamp, data: f.data }),
      size: { width: VIEW.width * 2, height: VIEW.height * 2 },
      quality: 100,
      fps: 60,
    });
  }
  let due = performance.now();
  for (const [i, key] of [...WORD].entries()) {
    due += PACE[i];
    await new Promise((r) => setTimeout(r, due - performance.now()));
    await page.keyboard.press(key);
  }
  await page.waitForTimeout(HOLD);
  const ended = Date.now();
  if (capture) await page.screencast.stop();
  const log = await page.evaluate(() => ({
    calls: window.__calls.filter((c) => c.command.startsWith("search_local")),
    seen: window.__seen,
    keys: window.__keys,
    unanswered: [...window.__unanswered],
  }));
  await page.close();
  return { ...log, frames, ended, problems };
}

/** Checks one take against the store's answers; returns the time from each key to its results. */
function check(take, name) {
  const fail = (why) => {
    throw new Error(`${name}: ${why}`);
  };
  if (take.problems.length) fail(take.problems.join("; "));
  const waits = [];
  for (let i = 1; i <= WORD.length; i++) {
    const text = WORD.slice(0, i);
    const call = take.calls.find((c) => c.args.text === text) ?? fail(`"${text}" was never searched`);
    const ids = call.answer.map((r) => r.id);
    // The list draws the rows in view only: they must be the first of the answer, in its order.
    // A list that was right already, as after a key that ruled nothing out, counts from the answer.
    const shown = take.seen.find(
      (s, k) => (take.seen[k + 1]?.at ?? Infinity) > call.answered && s.text === text && isAnswer(s.rows, ids),
    );
    if (!shown) fail(`the results of "${text}" were not shown as the store returned them`);
    waits.push(Math.max(shown.at, call.answered) - take.keys[i - 1].at);
  }
  // Once the first results are up, every list on screen is an answer of the store.
  const first = take.seen.findIndex((s) => s.at >= take.calls[0].answered);
  const answers = take.calls.map((c) => c.answer.map((r) => r.id));
  for (const s of take.seen.slice(first + 1)) {
    if (!answers.some((ids) => isAnswer(s.rows, ids))) fail("a list on screen is not an answer of the store");
  }
  return waits;
}

/** The last frame as a WebP picture; drawn by the browser, since not every ffmpeg can write WebP. */
async function picture(browser, frame, cut) {
  const page = await browser.newPage();
  const url = await page.evaluate(
    async ([src, c]) => {
      const image = new Image();
      image.src = src;
      await image.decode();
      const canvas = Object.assign(document.createElement("canvas"), { width: c.width, height: c.height });
      const g = canvas.getContext("2d");
      g.imageSmoothingQuality = "high";
      g.drawImage(image, c.x, c.y, c.w, c.h, 0, 0, c.width, c.height);
      return canvas.toDataURL("image/webp", 0.82);
    },
    [`data:image/jpeg;base64,${frame.toString("base64")}`, cut],
  );
  await page.close();
  return Buffer.from(url.split(",")[1], "base64");
}

/** The frames as they were on screen, encoded for the site. */
async function encode(browser, take, scheme, dir) {
  const list = take.frames
    .map((f, i) => {
      const file = join(dir, `${scheme}-${String(i).padStart(4, "0")}.jpg`);
      writeFileSync(file, f.data);
      const until = take.frames[i + 1]?.at ?? take.ended;
      return `file '${file}'\nduration ${((until - f.at) / 1000).toFixed(4)}`;
    })
    .join("\n");
  const last = join(dir, `${scheme}-${String(take.frames.length - 1).padStart(4, "0")}.jpg`);
  writeFileSync(join(dir, `${scheme}.txt`), `${list}\nfile '${last}'\n`);
  const sizes = [];
  for (const [name, cut] of Object.entries(CUTS)) {
    const video = join(dir, `${name}-${scheme}.mp4`);
    const poster = join(dir, `${name}-${scheme}.webp`);
    // The colours are tagged, or browsers would guess and the video would not match the page.
    const filter =
      `crop=${cut.w}:${cut.h}:${cut.x}:${cut.y},scale=${cut.width}:${cut.height}:flags=lanczos:out_color_matrix=bt709:out_range=tv,` +
      "fps=60,setsar=1,format=yuv420p,setparams=colorspace=bt709:color_primaries=bt709:color_trc=iec61966-2-1:range=tv";
    execFileSync(
      "ffmpeg",
      ["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", join(dir, `${scheme}.txt`), "-vf", filter,
        "-c:v", "libx264", "-preset", "veryslow", "-crf", "20", "-movflags", "+faststart", "-an", video],
      { stdio: ["ignore", "inherit", "inherit"] },
    );
    writeFileSync(poster, await picture(browser, take.frames.at(-1).data, cut));
    for (const [file, limit] of [[video, LIMIT_KB[name]], [poster, LIMIT_KB.poster]]) {
      const kb = statSync(file).size / 1000;
      if (kb > limit) throw new Error(`${file} is ${kb.toFixed(0)} KB, over ${limit} KB`);
      sizes.push([file, kb]);
    }
  }
  return sizes;
}

const dir = mkdtempSync(join(tmpdir(), "nomailer-record-"));
const shell = spawn(
  "cargo",
  ["test", "--release", "-p", "nomailer-desktop", "--bin", "nomailer-desktop", "--", "--ignored", "--nocapture", "--exact",
    "search_recording_test::serve_search_recording"],
  { cwd: root, stdio: ["pipe", "pipe", "inherit"], env: { ...process.env, NOMAILER_RECORD_DIR: join(dir, "data"), NOMAILER_RECORD_PORT: port } },
);
let browser;
try {
  await new Promise((ready, stopped) => {
    shell.stdout.on("data", (d) => String(d).includes("READY") && ready());
    shell.on("exit", (code) => stopped(new Error(`the shell stopped (${code})`)));
  });
  browser = await chromium.launch({ channel: "chrome", args: ["--force-device-scale-factor=2"] });
  await take(browser, "light", false); // Warms the store and the browser up.
  const files = [];
  const plain = [];
  const captured = [];
  for (const scheme of ["light", "dark"]) {
    plain.push(...check(await take(browser, scheme, false), `${scheme}, without capture`));
    const recorded = await take(browser, scheme, true);
    if (process.env.NOMAILER_RECORD_DEBUG) writeFileSync(join(process.env.NOMAILER_RECORD_DEBUG, `${scheme}.json`), JSON.stringify({ ...recorded, frames: recorded.frames.map((f) => f.at) }));
    captured.push(...check(recorded, scheme));
    console.log(scheme, "store ms per key:", recorded.calls.map((c) => c.store).join(" "), "| frames:", recorded.frames.length);
    if (recorded.unanswered.length) console.log("not answered:", recorded.unanswered.join("; "));
    files.push(...(await encode(browser, recorded, scheme, dir)));
  }
  const [a, b] = [median(plain), median(captured)];
  console.log(`key to results on screen, median: ${a.toFixed(1)} ms without capture, ${b.toFixed(1)} ms with it`);
  if (Math.abs(a - b) > 17) throw new Error("the capture changed the timing");
  mkdirSync(out, { recursive: true });
  for (const [file, kb] of files) {
    writeFileSync(join(out, file.slice(dir.length + 1)), readFileSync(file));
    console.log(file.slice(dir.length + 1), `${kb.toFixed(0)} KB`);
  }
} finally {
  await browser?.close();
  shell.stdin.end();
  rmSync(dir, { recursive: true, force: true });
}
