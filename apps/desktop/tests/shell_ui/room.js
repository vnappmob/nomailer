// Add room in the event editor: picker, chip, scheduling row, booking (p4-21).
await qa.press("Calendar");
await qa.wait(() => qa.calls("calendar.listOccurrences").length > 0, "the calendar");
// New event waits for the calendars to be listed; press until the editor opens.
const titleField = () => qa.all("input").find((i) => i.getAttribute("aria-label") === "Title");
await qa.wait(() => {
  if (!titleField()) qa.button(/New event/)?.click();
  return titleField();
}, "the event editor");
const title = await qa.wait(() => qa.all("input").find((i) => /Title/.test(i.getAttribute("aria-label") || i.placeholder || (i.id && document.querySelector(`label[for='${i.id}']`)?.textContent) || "")), "the title field");
qa.type(title, "Planning");
await qa.press(/Add room/);
const picker = await qa.waitDialog("Add room");
await qa.wait(() => /Projector/.test(picker.textContent), "Projector in the picker");
const search = qa.all("input", picker).find((i) => i.getAttribute("aria-label") === "Room or resource");
qa.type(search, "floor");
await qa.wait(() => !/Projector/.test(picker.textContent), "the search to leave Projector out");
qa.byText("Room B", picker).click();
await qa.wait(() => qa.all(".chip.room").some((c) => /Room B/.test(c.textContent)), "the room chip");
const assistant = await qa.wait(() => qa.all("[aria-label='Scheduling assistant']")[0], "the scheduling assistant");
await qa.wait(() => qa.byText("Room", assistant), "the room's row");
await qa.wait(() => qa.calls("calendar.lookupAvailability").flatMap((a) => a[1]).includes("room-b@example.test"), "free/busy of the room");
const send = qa.all("button").find((b) => /^Send/.test(qa.name(b)) && b.getClientRects().length);
send.click();
await qa.wait(() => qa.calls("calendar.createEvent").length > 0, "calendar.createEvent");
const attendees = JSON.stringify(qa.calls("calendar.createEvent")[0][2].attendees);
qa.expect(attendees === JSON.stringify([{ email: "room-b@example.test", name: "Room B", kind: "location" }]), `attendees ${attendees}`);
return { attendees };
