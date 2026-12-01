// Folders with subfolders (card ux-69): Work holds Alpha (which holds Deep) and Beta.
(() => {
  const f = (id, name, role, parentId, unread = 0) => ({ id, name, role, parentId, total: unread, unread, listComplete: true });
  window.__nomailerStubOverrides = {
    listMailboxes: [
      f(1, "Inbox", "inbox", null, 2),
      f(5, "Trash", "trash", null),
      f(10, "Work", null, null),
      f(11, "Alpha", null, 10, 1),
      f(12, "Deep", null, 11, 4),
      f(13, "Beta", null, 10),
    ],
  };
})();
