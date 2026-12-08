// An Inbox of 80 synthetic messages a second apart, so no day header falls between the first rows (card ux-109).
(() => {
  const now = Math.floor(Date.now() / 1000);
  const row = (i) => ({
    id: 1_000_000 + i,
    subject: `Synthetic subject ${i}`,
    from: [{ name: `Sender ${i % 20}`, email: `sender${i % 20}@example.test` }],
    receivedAt: now - i,
    unread: false,
    flagged: false,
    preview: `Preview of synthetic message ${i}.`,
    count: 1,
    unreadCount: 0,
  });
  const rows = (box, offset, limit) => {
    if (Number(box) !== 1) return [];
    const out = [];
    for (let i = Number(offset); i < Math.min(80, Number(offset) + Number(limit)); i++) out.push(row(i));
    return out;
  };
  window.__nomailerStubOverrides = { listConversations: rows, listEmails: rows, listConversation: (id) => [row(Number(id) % 1_000_000)] };
})();
