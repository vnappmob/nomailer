// Send later with a preset, from the composer window (p4-13).
const to = await qa.wait(() => qa.q("#compose-to"), "the To field");
qa.type(to, "avery@example.test");
to.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
qa.type(qa.q("#compose-subject"), "Quarterly numbers");
await qa.press("More ways to send");
await qa.press(/^Send later/);
const dialog = await qa.waitDialog("Send later");
qa.expect(/even if nomailer is closed/.test(dialog.textContent), `dialog text: ${dialog.textContent.slice(0, 120)}`);
(await qa.wait(() => dialog.querySelector('[data-preset="tomorrow-morning"]'), "the preset")).click();
const before = Date.now();
await qa.press("Schedule send", dialog);
await qa.wait(() => qa.calls("sendDraft").length === 1, "sendDraft");
const at = qa.calls("sendDraft")[0][2];
const when = new Date(at * 1000);
qa.expect(when.getHours() === 8, `scheduled at ${when}`);
qa.expect(at * 1000 > before && at * 1000 - before < 2 * 86400000, `scheduled at ${when}`);
return { at: when.toISOString() };
