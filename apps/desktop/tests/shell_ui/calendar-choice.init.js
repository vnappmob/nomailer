// Two accounts with calendars, one of them read-only, for the calendar list
// of the event editor (card ux-89).
const cal = (id, name, o = {}) => ({
  id, name, isDefault: false, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false, canSchedule: false, ...o,
});
window.__nomailerStubOverrides = {
  listAccounts: [
    { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: true, contacts: false },
    { id: 2, name: "Home", username: "minh@home.example.test", isDefault: false, calendar: true, contacts: false },
  ],
  "calendar.listCalendars": (a) =>
    a === 1 ? [cal(1, "Calendar", { isDefault: true }), cal(2, "Team"), cal(3, "Holidays", { mayWrite: false })] : [cal(101, "Family"), cal(102, "Appointments")],
  "calendar.listOccurrences": [],
};
localStorage.setItem("calendarLastUsed", "2");
