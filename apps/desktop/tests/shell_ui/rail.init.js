// Twenty synthetic accounts, so the rail's account icons overflow the
// 800 px window (card ux-47, D53).
window.__nomailerStubOverrides = {
  listAccounts: Array.from({ length: 20 }, (_, i) => ({
    id: i + 1,
    name: `Account ${i + 1}`,
    username: `user${i + 1}@example.test`,
    isDefault: i === 0,
    calendar: false,
    contacts: false,
  })),
  listMailboxes: (id) => [
    { id: id * 100, name: "Inbox", role: "inbox", parentId: null, total: id, unread: id, listComplete: true },
  ],
};
