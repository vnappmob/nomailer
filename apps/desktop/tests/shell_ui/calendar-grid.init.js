// One writable calendar with a synthetic event at 10:00 on every day from a
// week before today to a week after, so the week shown has events whatever
// the day the checks run (on a weekend the week views open on the coming
// week), for the time grid's drag gestures (card ux-115).
(() => {
  const today = new Date();
  const at = (day, hour) => new Date(today.getFullYear(), today.getMonth(), today.getDate() + day, hour, 0, 0).getTime();
  const events = [];
  for (let day = -7; day <= 7; day++) {
    events.push({ eventId: 100 + day, recurrenceId: null, start: at(day, 10), end: at(day, 11), allDay: false, title: "Team meeting", location: null, calendarIds: [1], recurring: false, myStatus: null, status: null, pending: false });
  }
  window.__nomailerStubOverrides = {
    listAccounts: [{ id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: true, contacts: false }],
    "calendar.listCalendars": [
      { id: 1, name: "Calendar", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false, canSchedule: false },
    ],
    "calendar.listOccurrences": events,
  };
})();
