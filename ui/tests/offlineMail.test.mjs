// Unit tests for the wording of offline mail (card ux-36, D49); run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  LIMITS,
  SPEEDS,
  SPEED_NOTE,
  WINDOWS,
  limitNotice,
  searchHint,
  searchIndexText,
  speedSummary,
  statusLine,
  updatingText,
  usagePercent,
  usageText,
} from "../src/lib/offlineMail.ts";

const MB = 1024 * 1024;
const base = {
  kind: "offline",
  windowMonths: 3,
  cacheMb: 2048,
  bodyBytes: 640 * MB,
  searchBytes: 85 * MB,
  stored: 12340,
  total: 48200,
  complete: false,
  state: "downloading",
  slow: false,
  speed: "standard",
  cutAt: null,
  serverSearch: true,
};

test("the choices are those of the design", () => {
  assert.deepEqual(
    WINDOWS.map((w) => w.label),
    ["Last month", "Last 3 months", "Last 6 months", "Last 12 months", "All"],
  );
  assert.deepEqual(
    LIMITS.map((l) => l.label),
    ["500 MB", "1 GB", "2 GB", "5 GB", "10 GB", "No limit"],
  );
});

test("usage names the limit, or none", () => {
  assert.equal(usageText(base), "640 MB of 2 GB used");
  assert.equal(usagePercent(base), 31);
  assert.equal(usageText({ ...base, cacheMb: null }), "640 MB used");
  assert.equal(usagePercent({ ...base, cacheMb: null }), null);
  assert.equal(usagePercent({ ...base, bodyBytes: 9000 * MB }), 100);
  assert.equal(searchIndexText(base), "Search index: 85 MB (kept for messages removed to save space)");
});

test("the limit notice names the date the window was cut at", () => {
  assert.equal(limitNotice(base), null);
  // Noon UTC, so every time zone gives the same day.
  const cutAt = Date.UTC(2026, 7, 3, 12) / 1000;
  assert.equal(
    limitNotice({ cutAt }),
    "Storage limit reached. Messages before 3 August 2026 are downloaded when you open them.",
  );
});

test("the status line", () => {
  assert.equal(statusLine({ ...base, state: "complete" }), "Message list: complete.");
  assert.equal(statusLine(base), "Message list: 12,340 of 48,200 messages. Downloading in the background.");
  assert.equal(
    statusLine({ ...base, slow: true }),
    "Message list: 12,340 of 48,200 messages. Downloading in the background (slower on battery).",
  );
  assert.equal(statusLine({ ...base, state: "waiting-network" }), "Message list: waiting for the network.");
  assert.equal(
    statusLine({ ...base, state: "slow-down" }),
    "The server asked the app to slow down. Downloading continues later.",
  );
  assert.equal(statusLine({ ...base, state: "low-power" }), "Paused while Low Power Mode is on.");
  assert.equal(statusLine({ ...base, state: "metered" }), "Paused on a metered network.");
  // Never more than the server's total.
  assert.match(statusLine({ ...base, stored: 50000 }), /48,200 of 48,200/);
});

test("the status bar counts every account together and goes when all are complete", () => {
  const a = { ...base, stored: 50, total: 100 };
  const b = { ...base, stored: 100, total: 100, complete: true, state: "complete" };
  assert.equal(updatingText([a, b]), "Updating message list · 75%");
  assert.equal(updatingText([{ ...a, complete: true }, b]), null);
  assert.equal(updatingText([]), null);
  // A POP3 account and a client without the information count for nothing.
  assert.equal(updatingText([{ ...base, kind: "downloads", complete: true }, null]), null);
});

test("the search hint follows what the account can do", () => {
  const done = { ...base, complete: true, state: "complete" };
  assert.equal(
    searchHint(done, false, false),
    "Searched all mail. Contents of messages downloaded to this computer (at least the last 3 months) are searched here; the server searches the rest.",
  );
  assert.equal(
    searchHint({ ...done, serverSearch: false, windowMonths: 12 }, false, false),
    "Searched the subject and people of all mail, and the contents of messages downloaded to this computer (at least the last year).",
  );
  assert.match(searchHint({ ...done, serverSearch: false, windowMonths: 0 }, false, false), /\(all messages\)\.$/);
  assert.equal(
    searchHint(done, true, false),
    "Searched all mail. Connect to search the contents of older messages.",
  );
  assert.match(
    searchHint({ ...base, stored: 64, total: 100 }, false, false),
    /^The message list is still downloading \(64%\), so some older messages may be missing\. Searched all mail\./,
  );
  const cutAt = Date.UTC(2026, 7, 3, 12) / 1000;
  assert.match(searchHint({ ...done, cutAt }, false, false), /\(at least messages received since 3 August 2026\)/);
  assert.equal(searchHint(null, false, true), "Searched on the server.");
  assert.equal(searchHint({ ...done, kind: "downloads" }, false, false), null);
  assert.equal(searchHint(null, false, false), null);
});

// Card perf-07 (D109): the words of the approved screen settings-offline-speed.
test("the download speeds are worded as the design says", () => {
  assert.deepEqual(
    SPEEDS.map((s) => [s.speed, s.label]),
    [
      ["fast", "Fast"],
      ["standard", "Standard (recommended)"],
      ["slow", "Slow"],
    ],
  );
  assert.equal(SPEEDS[0].description, "Downloads without pausing. Some servers may slow down or briefly block the account.");
  assert.equal(SPEEDS[1].description, "Pauses briefly between downloads. Suits most servers.");
  assert.equal(SPEEDS[2].description, "One download at a time. For servers with strict limits, or shared by many people.");
  assert.equal(
    SPEED_NOTE,
    "Recent mail in the Inbox is always downloaded first, as fast as possible, whatever you choose here.",
  );
  assert.equal(speedSummary("standard"), null);
  assert.equal(speedSummary("fast"), "Download speed: Fast");
  assert.equal(speedSummary("slow"), "Download speed: Slow");
});
