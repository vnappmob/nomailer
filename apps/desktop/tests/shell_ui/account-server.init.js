// Account details, Server tab (card ux-72): Personal is an IMAP account; the SMTP server refuses the sign-in.
window.__nomailerStubOverrides = {
  listAccounts: [
    { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1, calendar: false, contacts: false },
    { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2, calendar: false, contacts: false },
  ],
  testAccountSettings: (_id, s) => ({
    servers: [
      { role: "incoming", protocol: "IMAP", ...s.incoming, signedIn: true, kind: null, message: null },
      { role: "outgoing", protocol: "SMTP", ...s.outgoing, signedIn: false, kind: "auth", message: "The SMTP server refused the user name or password." },
    ],
    verdict: null,
    movedBecause: null,
    gained: [],
    lost: [],
    passed: false,
  }),
};
