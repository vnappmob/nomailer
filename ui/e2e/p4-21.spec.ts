/**
 * Card p4-21: the organization's directory, distribution lists, rooms and
 * resources, and Show as and Private ("Directory, rooms and event fields"
 * in docs/02-architecture.md and docs/06-design-system.md). The stub
 * bridge answers with a synthetic directory.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** A listed directory with a person, a list, a room and a resource. */
async function withDirectory(page: Page) {
  await page.addInitScript(() => {
    const directory = {
      state: "listed",
      refreshedAt: Date.now() - 5 * 60_000,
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
      suggestRecipients: (_account: unknown, query: string) =>
        String(query).toLowerCase().startsWith("sa")
          ? [
              { kind: "list", name: "Sales team", email: "sales@example.test", detail: "Distribution list", members: [] },
              { kind: "directory", name: "Sam Directory", email: "sam@example.test", detail: "Finance", members: [] },
            ]
          : [],
      "calendar.lookupAvailability": (_a: unknown, addresses: string[]) =>
        addresses.map((email) => ({ email, available: true, busy: [] })),
    };
  });
}

async function newEvent(page: Page) {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.getByRole("button", { name: /New event/ }).first().click();
  await page.getByRole("textbox", { name: /Title/ }).first().fill("Planning");
}

test("directory people and distribution lists are suggested, a list as one recipient", async ({ page }) => {
  await withDirectory(page);
  await newEvent(page);
  const attendees = page.locator("#event-attendees");
  await attendees.fill("sa");
  await expect(page.getByText("Distribution lists", { exact: true })).toBeVisible();
  await expect(page.getByText("Directory", { exact: true })).toBeVisible();
  await page.getByText("Sales team").first().click();
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  const sent = (create?.[2] as { attendees: { email: string }[] }).attendees.map((a) => a.email);
  expect(sent).toEqual(["sales@example.test"]);
});

test("the Directory view in Contacts is read-only and offers New message", async ({ page }) => {
  await withDirectory(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await page.getByRole("button", { name: "Directory" }).click();
  const list = page.getByRole("listbox", { name: "Directory entries" });
  await expect(list.getByText("Avery Example")).toBeVisible();
  await expect(list.getByText("Sales team")).toBeVisible();
  // Rooms are offered in the event editor, not here.
  await expect(list.getByText("Room B")).toHaveCount(0);
  await expect(page.getByText(/Read-only\. Updated 5 minutes ago\./)).toBeVisible();
  await list.getByText("Sales team").click();
  await expect(page.getByText("The server sends to every member of this list.")).toBeVisible();
  // Nothing in the directory can be changed: no edit or delete in its pane,
  // and the contact commands have no card to act on.
  const pane = page.getByRole("region", { name: "Directory" });
  await expect(pane.getByRole("button", { name: /Edit|Delete/ })).toHaveCount(0);
  for (const b of await page.getByRole("button", { name: /^(Edit|Delete)$/ }).all()) await expect(b).toBeDisabled();
  await page.getByRole("button", { name: "Refresh" }).click();
  await expect.poll(() => calls(page)).toContain("refreshDirectory");
  await page.getByRole("searchbox", { name: "Search the directory" }).fill("plan");
  await expect(list.getByText("Sales team")).toHaveCount(0);
  await expect(list.getByText("Avery Example")).toBeVisible();
});

test("a refused directory says so", async ({ page }) => {
  await withDirectory(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides!.directoryList = { state: "refused", refreshedAt: Date.now(), entries: [] };
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await page.getByRole("button", { name: "Directory" }).click();
  await expect(page.getByText("Your server does not share its directory.")).toBeVisible();
});

test("a room is added from the directory, booked as a location and shown with its answer", async ({ page }) => {
  await withDirectory(page);
  await newEvent(page);
  await page.getByRole("button", { name: /Add room/ }).click();
  const picker = page.getByRole("dialog", { name: "Add room" });
  await expect(picker.getByText("Projector")).toBeVisible();
  await picker.getByRole("searchbox", { name: "Room or resource" }).fill("floor");
  await expect(picker.getByText("Projector")).toHaveCount(0);
  await picker.getByText("Room B").click();
  await expect(page.locator(".chip.room", { hasText: "Room B" })).toBeVisible();
  // The scheduling assistant has a row for the room.
  await expect(page.getByLabel("Scheduling assistant").getByText("Room", { exact: true })).toBeVisible();
  await expect.poll(async () => (await argsOf(page, "calendar.lookupAvailability")).flatMap((a) => a[1] as string[])).toContain(
    "room-b@example.test",
  );
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect((create?.[2] as { attendees: { email: string; kind: string | null }[] }).attendees).toEqual([
    { email: "room-b@example.test", name: "Room B", kind: "location" },
  ]);
});

test("Show as and Private are saved, and shown in the calendar", async ({ page }) => {
  await withDirectory(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides!["calendar.listOccurrences"] = () => {
      const day = new Date();
      day.setHours(0, 0, 0, 0);
      const at = (h: number) => day.getTime() + h * 3_600_000;
      const o = (eventId: number, title: string, h: number, extra: object) => ({
        eventId,
        recurrenceId: null,
        start: at(h),
        end: at(h + 1),
        allDay: false,
        title,
        location: null,
        calendarIds: [1],
        recurring: false,
        myStatus: null,
        status: null,
        pending: false,
        ...extra,
      });
      return [o(61, "Lunch", 12, { showAs: "free" }), o(62, "Doctor", 15, { showAs: "busy", private: true })];
    };
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect(page.locator(".event.free", { hasText: "Lunch" }).first()).toBeAttached();
  await expect(page.locator(".event", { hasText: "Doctor" }).locator(".lock").first()).toBeAttached();
  await page.getByRole("button", { name: /New event/ }).first().click();
  await page.getByRole("textbox", { name: /Title/ }).first().fill("Planning");
  await page.getByRole("combobox", { name: "Show as" }).selectOption("tentative");
  await page.getByRole("checkbox", { name: "Private" }).check();
  await expect(page.getByText("Others who see this calendar see only the time.")).toBeVisible();
  await page.getByRole("button", { name: /^Save/ }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  const input = create?.[2] as { showAs: string | null; private: boolean | null };
  expect(input.showAs).toBe("tentative");
  expect(input.private).toBe(true);
});

test("an invitation offers only Free and Busy and Private stays the organizer's", async ({ page }) => {
  await withDirectory(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides!["calendar.loadEvent"] = () => ({
      eventId: 21,
      recurrenceId: null,
      calendarIds: [1],
      title: "Team meeting",
      description: null,
      location: "Room 1",
      start: "2027-03-12T10:00:00",
      end: "2027-03-12T11:00:00",
      timeZone: null,
      allDay: false,
      recurring: false,
      repeat: null,
      repeatCustom: false,
      reminderMinutes: 15,
      participants: [],
      organizer: "boss@example.test",
      myStatus: "accepted",
      mayWrite: true,
      mayDelete: true,
      attendees: [],
      isOrganizer: false,
      canNotify: false,
      showAs: "tentative",
      private: true,
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.locator(".event", { hasText: "Team meeting" }).first().dispatchEvent("dblclick");
  const showAs = page.getByRole("combobox", { name: "Show as" });
  await expect(showAs.locator("option")).toHaveText(["Free", "Busy"]);
  await expect(showAs).toHaveValue("busy");
  await expect(page.getByRole("checkbox", { name: "Private" })).toBeDisabled();
});
