// A POP account whose folders are on this computer, with a rule that files into Orders (p6-03, D74).
(() => {
  const folder = (id, name, role, parentId = null, total = 0) => ({ id, name, role, parentId, total, unread: 0, listComplete: true });
  const boxes = [
    folder(1, "Inbox", "inbox", null, 3),
    folder(3, "Sent", "sent"),
    folder(5, "Trash", "trash"),
    folder(10, "Orders", null, null, 128),
    folder(11, "Deliveries", null),
  ];
  let next = 100;
  const rule = (name, path) => ({
    block: 1,
    name,
    enabled: true,
    rule: { name, enabled: true, conditions: [], markRead: false, flag: false, action: "move", folder: path, stop: false },
    summary: "",
    reason: null,
    canToggle: true,
    webmail: false,
    changed: false,
  });
  window.__nomailerStubOverrides = {
    listAccounts: [{ id: 1, name: "Harbor Shop", username: "shop@example.test", isDefault: true, calendar: false, contacts: false, downloadsMail: true, leavesOnServer: true }],
    listMailboxes: () => boxes,
    createMailbox: (_a, name, parentId) => {
      const made = folder(next++, name, null, parentId);
      boxes.push(made);
      return made;
    },
    folderDeletion: "deletedItems",
    getRules: {
      supported: true, script: null, base: "B", expected: "B", rows: [rule("Order confirmations", "Orders")],
      folders: boxes.map((b) => b.name), folderRoles: boxes.map((b) => b.role), folderSeparator: "/",
      blocked: [], reserved: null, unreadable: null, pending: false, error: null, conflict: null, local: true, webmailFilters: [],
    },
  };
})();
