// Unit tests for the rail's account filter (card ux-47, D53): what a click on
// the rail does, which accounts the folder pane shows, and when the filter
// clears. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { filterAfterOpen, liveFilter, paneAccounts, railClick, railSelected } from "../src/lib/railFilter.ts";

const accounts = [
  { id: 1, parentId: null },
  { id: 3, parentId: 1 },
  { id: 2, parentId: null },
  { id: 4, parentId: null },
];

test("an account icon in Mail filters on that account", () => {
  assert.deepEqual(railClick({ module: "mail", filter: null }, { account: 2 }), { module: "mail", filter: 2 });
  assert.deepEqual(railClick({ module: "mail", filter: 4 }, { account: 2 }), { module: "mail", filter: 2 });
});

test("Mail in Mail shows every account again", () => {
  assert.deepEqual(railClick({ module: "mail", filter: 2 }, "mail"), { module: "mail", filter: null });
  assert.deepEqual(railClick({ module: "mail", filter: null }, "mail"), { module: "mail", filter: null });
});

test("the filter is kept through Calendar and Contacts and Mail returns to it", () => {
  const cal = railClick({ module: "mail", filter: 2 }, "calendar");
  assert.deepEqual(cal, { module: "calendar", filter: 2 });
  const con = railClick(cal, "contacts");
  assert.deepEqual(con, { module: "contacts", filter: 2 });
  assert.deepEqual(railClick(con, "mail"), { module: "mail", filter: 2 });
});

test("an account icon in Calendar or Contacts opens Mail filtered on it", () => {
  assert.deepEqual(railClick({ module: "calendar", filter: null }, { account: 4 }), { module: "mail", filter: 4 });
  assert.deepEqual(railClick({ module: "contacts", filter: 2 }, { account: 1 }), { module: "mail", filter: 1 });
});

test("exactly one of Mail or an account is selected in Mail; none in other modules", () => {
  assert.equal(railSelected({ module: "mail", filter: null }), "mail");
  assert.equal(railSelected({ module: "mail", filter: 2 }), 2);
  assert.equal(railSelected({ module: "calendar", filter: 2 }), "calendar");
  assert.equal(railSelected({ module: "contacts", filter: null }), "contacts");
});

test("the folder pane shows the filtered account and the linked accounts under it", () => {
  assert.deepEqual(
    paneAccounts(accounts, null).map((a) => a.id),
    [1, 3, 2, 4],
  );
  assert.deepEqual(
    paneAccounts(accounts, 1).map((a) => a.id),
    [1, 3],
  );
  assert.deepEqual(
    paneAccounts(accounts, 4).map((a) => a.id),
    [4],
  );
});

test("a filter on an account that is gone, a linked account or with one own account is no filter", () => {
  assert.equal(liveFilter(accounts, 2), 2);
  assert.equal(liveFilter(accounts, 9), null);
  assert.equal(liveFilter(accounts, 3), null);
  assert.equal(liveFilter(accounts, null), null);
  assert.equal(
    liveFilter(
      [
        { id: 1, parentId: null },
        { id: 3, parentId: 1 },
      ],
      1,
    ),
    null,
  );
});

test("opening a folder of another account clears the filter; its own or a linked one keeps it", () => {
  assert.equal(filterAfterOpen(accounts, 1, 1), 1);
  assert.equal(filterAfterOpen(accounts, 1, 3), 1);
  assert.equal(filterAfterOpen(accounts, 1, 2), null);
  assert.equal(filterAfterOpen(accounts, null, 2), null);
  // No open account yet: nothing to compare with.
  assert.equal(filterAfterOpen(accounts, 2, null), 2);
});
