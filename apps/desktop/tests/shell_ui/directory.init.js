// A listed directory with a person, a list, a room and a resource (p4-21).
(() => {
  const directory = {
    state: "listed",
    refreshedAt: Date.now() - 5 * 60000,
    entries: [
      { id: "a", kind: "individual", name: "Avery Example", email: "avery@example.test", description: "Planning" },
      { id: "g", kind: "group", name: "Sales team", email: "sales@example.test", description: null },
      { id: "r", kind: "location", name: "Room B", email: "room-b@example.test", description: "3rd floor, 6 seats" },
      { id: "p", kind: "resource", name: "Projector", email: "projector@example.test", description: null },
    ],
  };
  window.__nomailerStubOverrides = {
    directoryList: directory,
    refreshDirectory: directory,
    suggestRecipients: (_account, query) =>
      String(query).toLowerCase().startsWith("sa")
        ? [
            { kind: "list", name: "Sales team", email: "sales@example.test", detail: "Distribution list", members: [] },
            { kind: "directory", name: "Sam Directory", email: "sam@example.test", detail: "Finance", members: [] },
          ]
        : [],
    "calendar.lookupAvailability": (_a, addresses) => addresses.map((email) => ({ email, available: true, busy: [] })),
  };
})();
