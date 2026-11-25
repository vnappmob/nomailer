// Unit tests for the print documents (card p4-20): escaping, structure and the
// policy of what is printed. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  PRINT_CSP,
  agendaPrintDocument,
  calendarPrintDocument,
  escapeHtml,
  memoHeader,
  messagePrintDocument,
  safeColour,
} from "../src/lib/printDoc.ts";

const base = {
  subject: "Q3 <plan> & \"notes\"",
  from: [{ name: "Ada <script>", email: "ada@example.test" }],
  to: [{ name: null, email: "bob@example.test" }],
  cc: [],
  date: "Tue 22 Nov 2026, 09:05",
  attachments: ["plan.pdf", "<img src=x onerror=alert(1)>.png"],
  html: null,
  text: "Line one\n<b>not bold</b>",
};

test("escaping covers the characters that matter in text and quoted attributes", () => {
  assert.equal(escapeHtml(`<a href="x" title='y'>&`), "&lt;a href=&quot;x&quot; title=&#39;y&#39;&gt;&amp;");
});

test("the memo header escapes every value and lists what the message has", () => {
  const h = memoHeader(base);
  assert.ok(h.includes("Q3 &lt;plan&gt; &amp; &quot;notes&quot;"));
  assert.ok(h.includes("Ada &lt;script&gt;"));
  assert.ok(!h.includes("<script"));
  assert.ok(!h.includes("<img"));
  assert.ok(h.includes("<th scope=\"row\">Attachments</th>"));
  assert.ok(!h.includes(">Cc<"), "no empty Cc row");
});

test("a message without a subject says so", () => {
  assert.ok(memoHeader({ ...base, subject: "  " }).includes("(no subject)"));
});

test("a text message becomes an escaped pre under our own policy", () => {
  const doc = messagePrintDocument(base);
  assert.ok(doc.includes(PRINT_CSP));
  assert.ok(doc.includes("Line one\n&lt;b&gt;not bold&lt;/b&gt;"));
  assert.ok(!doc.includes("<b>not bold"));
});

const core =
  `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'"><style>:where(body){margin:24px}</style></head><body><p>Hello</p></body></html>`;

test("an HTML message keeps the core's document and gets the header inside its body", () => {
  const doc = messagePrintDocument({ ...base, html: core });
  assert.ok(doc.includes(`content="default-src 'none'"`), "the core's policy is kept");
  assert.ok(doc.indexOf(".nm-memo") < doc.indexOf("</head>"), "print style in the head");
  assert.ok(doc.indexOf("<body><header class=\"nm-memo\">") > 0, "header first in the body");
  assert.ok(doc.indexOf("<p>Hello</p>") > doc.indexOf("</header>"));
  assert.equal(doc.match(/<body>/g)?.length, 1);
});

test("a document that is not the core's shape is not trusted: the text is printed instead", () => {
  const doc = messagePrintDocument({ ...base, html: "<p>no head</p>" });
  assert.ok(doc.includes(PRINT_CSP));
  assert.ok(!doc.includes("<p>no head</p>"));
});

const week = {
  title: "23 – 29 November 2026",
  kind: "week",
  weekdays: ["Mon", "Tue"],
  days: [
    { label: "Mon 23", inRange: true, items: [{ time: "09:00 – 10:00", title: "Plan <b>", location: "Room \"4\"", colour: "#336699" }] },
    { label: "Tue 24", inRange: false, items: [{ time: "All day", title: "Away", location: null, colour: "red; background:url(x)" }] },
  ],
};

test("a calendar grid has a column per weekday and escapes titles", () => {
  const doc = calendarPrintDocument(week);
  assert.equal(doc.match(/<th>/g)?.length, 2);
  assert.ok(doc.includes("Plan &lt;b&gt;"));
  assert.ok(doc.includes("Room &quot;4&quot;"));
  assert.ok(doc.includes('style="--c:#336699"'));
  assert.ok(doc.includes('class="out"'));
  assert.ok(!doc.includes("background:url"), "an unsafe colour is dropped");
});

test("only plain colours pass", () => {
  assert.equal(safeColour("#abc"), "#abc");
  assert.equal(safeColour("#AABBCC"), "#AABBCC");
  assert.equal(safeColour("red"), null);
  assert.equal(safeColour(null), null);
  assert.equal(safeColour("#fff;x"), null);
});

test("a day is a list and an empty day says so", () => {
  const day = { title: "Monday", kind: "day", weekdays: [], days: [{ label: "Mon", inRange: true, items: [] }] };
  assert.ok(calendarPrintDocument(day).includes("Nothing is scheduled."));
  const one = { ...day, days: [week.days[0]] };
  assert.ok(calendarPrintDocument(one).includes("<li"));
});

test("the agenda lists only days with items", () => {
  const doc = agendaPrintDocument("Upcoming", [week.days[0], { label: "Wed 25", inRange: true, items: [] }]);
  assert.ok(doc.includes("<h2>Mon 23</h2>"));
  assert.ok(!doc.includes("Wed 25"));
  assert.ok(agendaPrintDocument("Upcoming", []).includes("Nothing is scheduled."));
});
