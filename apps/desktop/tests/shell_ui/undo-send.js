// Send with the undo delay on: the send is held for the chosen seconds (p4-13).
const to = await qa.wait(() => qa.q("#compose-to"), "the To field");
qa.type(to, "avery@example.test");
to.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
qa.type(qa.q("#compose-subject"), "Quarterly numbers");
const before = Math.floor(Date.now() / 1000);
const send = await qa.wait(() => qa.all("button").find((b) => /^Send/.test(qa.name(b)) && !b.disabled), "Send");
send.click();
await qa.wait(() => qa.calls("sendDraft").length === 1, "sendDraft");
const at = qa.calls("sendDraft")[0][2];
qa.expect(at - before >= 10 && at - before <= 12, `held until +${at - before} s`);
return { heldFor: at - before };
