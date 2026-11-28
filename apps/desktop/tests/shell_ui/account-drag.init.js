// Three synthetic accounts to reorder (card ux-51).
window.__nomailerStubOverrides = {
  listAccounts: [
    { id: 1, name: "Work", username: "work@example.test", isDefault: true, calendar: false, contacts: false },
    { id: 2, name: "Personal", username: "me@example.test", isDefault: false, calendar: false, contacts: false },
    { id: 4, name: "Shop", username: "shop@example.test", isDefault: false, calendar: false, contacts: false },
  ],
  listMailboxes: (id) => [
    { id: id * 100, name: "Inbox", role: "inbox", parentId: null, total: id, unread: 0, listComplete: true },
  ],
};
