// Unit tests for the calendar inside Mail (card ux-118): where My Day goes,
// the peek's hover timing and the agenda rules. `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  HoverIntent,
  MYDAY_LIST_MIN,
  PEEK_CLOSE_MS,
  PEEK_OPEN_MS,
  dayRows,
  dockedListWidth,
  focusRow,
  laterLine,
  meetingLink,
  myDayPlace,
  nextDayLine,
  overlayWidth,
  peekAgenda,
  readFlag,
  rowLabel,
  writeFlag,
} from "../src/calendar/myDay.ts";
import { calendarShown } from "../src/calendar/visibility.ts";
import { viewMode } from "../src/lib/mailview.ts";

const RAIL = 64;
/** The inputs for a window `w` wide with the folder pane at 232 px and the list at 360 px. */
function at(w, reader = "right") {
  const shell = w - RAIL;
  const m = viewMode(shell, reader);
  return { shell, folders: 232, list: 360, flyout: m.flyout, single: m.single, reader };
}

test("My Day docks only when the reading pane keeps 560 px after the list shrinks to 320 px", () => {
  // 232 + 320 + 560 + 264 = 1376 px of shell.
  assert.equal(myDayPlace({ ...at(1440), shell: 1376 }), "dock");
  assert.equal(myDayPlace({ ...at(1440), shell: 1375 }), "overlay");
  assert.equal(myDayPlace(at(1440)), "dock");
  assert.equal(myDayPlace(at(1280)), "overlay");
  assert.equal(myDayPlace(at(1420)), "overlay"); // 1356 px of shell
});

test("the list gives way first, never below 320 px; the reading pane keeps 560 px", () => {
  const s = at(1440); // 1376 px: exactly the minimum
  assert.equal(dockedListWidth(s), MYDAY_LIST_MIN);
  const wide = at(1800); // 1736 px: the list keeps its 360 px
  assert.equal(dockedListWidth(wide), 360);
  const mid = { ...at(1440), shell: 1400 };
  assert.equal(dockedListWidth(mid), 344);
  assert.equal(mid.shell - mid.folders - dockedListWidth(mid) - 264, 560);
});

test("with the reading pane below, docked when the list and reading column keeps 560 px", () => {
  assert.equal(myDayPlace({ ...at(1200, "bottom"), shell: 232 + 264 + 560 }), "dock");
  assert.equal(myDayPlace({ ...at(1200, "bottom"), shell: 232 + 264 + 559 }), "overlay");
});

test("below the breakpoints, with no reading pane or unmeasured, always over the content", () => {
  assert.equal(myDayPlace(at(900)), "overlay"); // folder flyout
  assert.equal(myDayPlace(at(800)), "overlay"); // one pane
  assert.equal(myDayPlace({ ...at(2400), reader: "off", single: true }), "overlay");
  assert.equal(myDayPlace({ ...at(2400), shell: 0 }), "overlay");
  assert.equal(myDayPlace(at(1150, "bottom")), "overlay"); // 1086 px: flyout below 1100 of shell
});

test("the overlay is 264 px, narrower only in a very narrow window", () => {
  assert.equal(overlayWidth(836), 264);
  assert.equal(overlayWidth(300), 252);
  assert.equal(overlayWidth(0), 264);
});

/** Timers run by hand. */
function fakeTimers() {
  let t = 0;
  let id = 0;
  const pending = new Map();
  return {
    set: (run, ms) => {
      pending.set(++id, { run, due: t + ms });
      return id;
    },
    clear: (h) => pending.delete(h),
    advance(ms) {
      t += ms;
      for (const [k, p] of [...pending]) {
        if (p.due <= t) {
          pending.delete(k);
          p.run();
        }
      }
    },
  };
}

test("the peek opens after the pointer rests 500 ms, not when it passes over", () => {
  const clock = fakeTimers();
  const log = [];
  const h = new HoverIntent(() => log.push("open"), () => log.push("close"), clock);
  h.enter();
  clock.advance(PEEK_OPEN_MS - 1);
  h.leave();
  clock.advance(1000);
  assert.deepEqual(log, []);
  h.enter();
  clock.advance(PEEK_OPEN_MS);
  assert.deepEqual(log, ["open"]);
});

test("the peek closes 300 ms after the pointer left the button and the peek, and stays when it comes back", () => {
  const clock = fakeTimers();
  const log = [];
  const h = new HoverIntent(() => log.push("open"), () => log.push("close"), clock);
  h.enter();
  clock.advance(PEEK_OPEN_MS);
  h.leave(); // from the button…
  clock.advance(PEEK_CLOSE_MS - 50);
  h.enter(); // …onto the peek
  clock.advance(PEEK_CLOSE_MS * 2);
  assert.deepEqual(log, ["open"]);
  h.leave();
  clock.advance(PEEK_CLOSE_MS);
  assert.deepEqual(log, ["open", "close"]);
});

test("a peek opened by a key has no open timer; once closed, a leave starts nothing", () => {
  const clock = fakeTimers();
  const log = [];
  const h = new HoverIntent(() => log.push("open"), () => log.push("close"), clock);
  h.opened();
  h.enter();
  clock.advance(PEEK_OPEN_MS * 2);
  assert.deepEqual(log, []);
  h.closed();
  h.leave();
  clock.advance(PEEK_CLOSE_MS * 2);
  assert.deepEqual(log, []);
});

// ---- agenda -------------------------------------------------------------------------

const D = (day, h, m = 0) => new Date(2026, 10, day, Math.floor(h), m + Math.round((h % 1) * 60)).getTime();
const ev = (title, day, from, to, extra = {}) => ({
  title,
  start: D(day, from),
  end: D(day, to),
  allDay: false,
  location: null,
  status: null,
  myStatus: null,
  ...extra,
});
const NOW = D(25, 10, 40);
const LIST = [
  ev("Team stand-up", 25, 9, 9.25),
  ev("Early call", 25, 8, 8.5),
  ev("Vendor review prep", 25, 10, 11, { location: "Room 3" }),
  ev("1:1 with Lan", 25, 10.5, 11),
  ev("Dentist", 25, 15, 16),
  ev("Pilot users call", 25, 16.5, 17, { location: "https://meet.example.test/pilot" }),
  ev("Design review", 26, 14, 15, { myStatus: "tentative" }),
  ev("Q4 vendor review", 26, 16, 17),
  ev("Declined", 26, 9, 10, { myStatus: "declined" }),
  ev("Inventory", 27, 11.5, 12),
  ev("Parcel", 27, 15.5, 16),
  ev("Far", 30, 9, 10),
];

test("the peek shows today from the last finished event, the next day, and one line for the day after", () => {
  const a = peekAgenda(LIST, NOW);
  assert.equal(a.days.length, 2);
  assert.deepEqual(a.days[0].rows.map((r) => r.o.title), ["Team stand-up", "Vendor review prep", "1:1 with Lan", "Dentist", "Pilot users call"]);
  const [past, live] = a.days[0].rows;
  assert.equal(past.past, true);
  assert.equal(live.now, true);
  // The now line after the events in progress.
  assert.equal(a.days[0].nowAt, 3);
  assert.deepEqual(a.days[1].rows.map((r) => r.o.title), ["Design review", "Q4 vendor review"]);
  assert.equal(a.days[1].rows[0].tentative, true);
  assert.deepEqual(a.later && { day: a.later.day.getDate(), count: a.later.count }, { day: 27, count: 2 });
  assert.equal(laterLine(new Date(2026, 10, 27), 4), "Friday 27 Nov: 4 events");
});

test("days without events are left out; nothing else today keeps today's last event", () => {
  const evening = D(25, 18);
  const a = peekAgenda(LIST, evening);
  assert.equal(a.days[0].nothingElse, true);
  assert.deepEqual(a.days[0].rows.map((r) => r.o.title), ["Pilot users call"]);
  const later = peekAgenda(LIST.filter((o) => o.start >= D(27, 0)), NOW);
  assert.deepEqual(later.days.map((d) => d.day.getDate()), [27, 30]);
  assert.equal(later.later, null);
  assert.deepEqual(peekAgenda([], NOW), { days: [], later: null });
});

test("My Day's day: all-day events first, then timed, and the foot line for the next day", () => {
  const leave = { ...ev("On leave", 23, 0, 0), allDay: true, start: D(23, 0), end: D(26, 0) };
  const d = dayRows([...LIST, leave], new Date(2026, 10, 25), NOW);
  assert.equal(d.rows[0].o.title, "On leave");
  assert.equal(d.rows[0].time, "All day");
  assert.equal(d.rows.length, 7);
  const next = dayRows(LIST, new Date(2026, 10, 26), NOW);
  assert.equal(next.nowAt, -1);
  assert.equal(nextDayLine(next, NOW), "Tomorrow: 2 events, first at 14:00");
  assert.equal(nextDayLine(dayRows([], new Date(2026, 10, 26), NOW), NOW), "Tomorrow: no events");
});

test("keyboard focus starts on the event in progress, else the next", () => {
  const d = dayRows(LIST, new Date(2026, 10, 25), NOW);
  assert.equal(d.rows[focusRow(d.rows, NOW)].o.title, "Vendor review prep");
  assert.equal(d.rows[focusRow(d.rows, D(25, 12))].o.title, "Dentist");
  assert.equal(focusRow(d.rows, D(25, 20)), -1);
});

test("rows read their time, title, place and state; Join only for an https address", () => {
  const d = dayRows(LIST, new Date(2026, 10, 25), NOW);
  const live = d.rows.find((r) => r.o.title === "Vendor review prep");
  assert.equal(rowLabel(live), "10:00 to 11:00, Vendor review prep, Room 3, now");
  assert.equal(meetingLink("Online: https://meet.example.test/x?id=1 (dial in)"), "https://meet.example.test/x?id=1");
  assert.equal(meetingLink("http://meet.example.test/x"), null);
  assert.equal(meetingLink(null), null);
});

test("the stored choice reads its default when storage fails", () => {
  const map = new Map();
  const store = () => ({ getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, v) });
  assert.equal(readFlag(store, "myDay", false), false);
  writeFlag(store, "myDay", true);
  assert.equal(readFlag(store, "myDay", false), true);
  const broken = () => {
    throw new Error("no storage");
  };
  assert.equal(readFlag(broken, "myDay", false), false);
  writeFlag(broken, "myDay", true);
});

test("calendar visibility follows the per-installation choice, then the server's", () => {
  const c = { id: 7, isVisible: true };
  assert.equal(calendarShown({}, {}, 1, c), true);
  assert.equal(calendarShown({ 1: [7] }, {}, 1, c), false);
  assert.equal(calendarShown({}, { 1: [7] }, 1, { id: 7, isVisible: false }), true);
});
