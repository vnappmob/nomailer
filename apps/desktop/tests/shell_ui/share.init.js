// A shared mailbox (account 7) beside the own account, with a share on Projects (p4-16).
(() => {
    const identity = (id, name, email) => ({ id, name, email, htmlSignature: "", replySignature: null });
    const folder = (id, name, role, extra = {}) => ({
      id,
      name,
      role,
      parentId: null,
      total: 0,
      unread: 0,
      listComplete: true,
      ...extra,
    });
    const owner = ["mayReadItems", "mayAddItems", "mayRemoveItems", "maySetSeen", "maySetKeywords", "mayCreateChild", "mayRename", "mayDelete", "mayShare"];
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
        { id: 7, name: "Team Mailbox", username: "pilot@example.test", isDefault: false, parentId: 1, ownerEmail: "team@example.test", sendOnBehalf: true },
      ],
      listIdentities: (accountId) => (accountId === 1 ? [identity(1, "Pilot", "pilot@example.test")] : []),
      listMailboxes: (accountId) =>
        accountId === 7
          ? [
              folder(70, "Team inbox", "inbox", { readOnly: true, canShare: false, rights: ["mayReadItems"] }),
              folder(71, "Requests", null, { readOnly: false, canShare: false, rights: ["mayReadItems", "maySetSeen", "mayAddItems"] }),
            ]
          : [
              folder(1, "Inbox", "inbox", { rights: owner, canShare: true }),
              folder(2, "Drafts", "drafts", { rights: owner, canShare: true }),
              folder(3, "Sent", "sent", { rights: owner, canShare: true }),
              folder(5, "Trash", "trash", { rights: owner, canShare: true }),
              folder(6, "Projects", null, { rights: owner, canShare: true }),
            ],
      folderShares: (mailboxId) =>
        mailboxId === 6 ? [{ principalId: "p3", name: "Sam Example", email: "sam@example.test", preset: "reviewer", pending: false }] : [],
      sharedWithMe: (accountId) =>
        accountId === 1
          ? [
              {
                accountId: 7,
                name: "Team Mailbox",
                ownerEmail: "team@example.test",
                folders: [{ name: "Team inbox", preset: null }, { name: "Requests", preset: "editor" }],
                calendars: [{ name: "Team calendar", preset: "editor" }],
                addressBooks: [],
              },
            ]
          : [],
      loadDraft: {
        id: 100,
        accountId: 1,
        identityId: 1,
        to: "",
        cc: "",
        bcc: "",
        subject: "",
        bodyHtml: "",
        quote: null,
        sending: false,
        onBehalfOf: null,
      },
    };
})();
