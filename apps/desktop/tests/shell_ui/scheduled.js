// The Scheduled list: a held send is listed and taken back (p4-13).
const section = await qa.wait(
  () => qa.all("[role=region], section").find((s) => s.getAttribute("aria-label") === "Scheduled" && /Contract/.test(s.textContent)),
  "the Scheduled section",
);
qa.expect(/Scheduled for/.test(section.textContent) && /The server holds it/.test(section.textContent), `section: ${section.textContent.slice(0, 160)}`);
await qa.press("Cancel send", section);
await qa.wait(() => qa.calls("unscheduleDraft").length === 1, "unscheduleDraft");
const toast = await qa.wait(() => qa.q(".toast"), "the toast");
qa.expect(/Cancelling the scheduled send/.test(toast.textContent), `toast ${toast.textContent}`);
return { toast: toast.textContent.trim() };
