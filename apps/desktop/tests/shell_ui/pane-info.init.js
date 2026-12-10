// A mail account with one calendar and one address book, and an account
// without either whose server cannot create one, so the Calendar and Contacts
// side panes show the info strip at their foot (cards ux-113, ux-122).
window.__nomailerStubOverrides = {
  listAccounts: [
    { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: true, contacts: true },
    {
      id: 52, name: "shop@shop.example.test", username: "shop@shop.example.test", isDefault: false, calendar: true, contacts: true,
      mail: false, host: "shop.example.test", colour: 5, canCreateCalendars: false, canCreateAddressBooks: false,
      dav: { calendars: "https://shop.example.test/c/", contacts: "https://shop.example.test/d/", address: "shop@shop.example.test", via: "srv" },
    },
  ],
  "calendar.listCalendars": (a) =>
    a === 1 ? [{ id: 1, name: "Calendar", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false }] : [],
  "calendar.listOccurrences": [],
  listAddressBooks: (a) => (a === 1 ? [{ id: 1, name: "Personal", isDefault: true, mayWrite: true, contacts: 0, groups: [] }] : []),
  davSyncStates: [],
};
