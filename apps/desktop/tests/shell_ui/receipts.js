// The read-receipt bar asks, sends or declines, and goes away (p4-14).
const row = (subject) => qa.wait(() => qa.all("button.row").find((b) => b.textContent.includes(subject)), subject);
const bar = () => qa.all("[role=region], section").find((r) => r.getAttribute("aria-label") === "Read receipt");
(await row("Lunch on Friday")).click();
const first = await qa.wait(bar, "the receipt bar");
qa.expect(/asked to be notified when you read this message/.test(first.textContent), `bar: ${first.textContent}`);
await qa.press("Send receipt", first);
await qa.wait(() => !bar(), "the bar to go");
await qa.wait(() => qa.calls("answerReceipt").length === 1, "answerReceipt");
(await row("Build report")).click();
const second = await qa.wait(bar, "the receipt bar again");
await qa.press("Don't send", second);
await qa.wait(() => !bar(), "the bar to go again");
await qa.wait(() => qa.calls("answerReceipt").length === 2, "the second answerReceipt");
const answers = JSON.stringify(qa.calls("answerReceipt"));
qa.expect(answers === "[[12,true],[13,false]]", `answers ${answers}`);
return { answers };
