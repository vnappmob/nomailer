// The Server tab of Account details in a real WKWebView: a failed Test is a red block pinned directly above
// the footer (outside the scrolling form) and outlines the Password field; hidden window, nothing shown.
const row = await qa.wait(() => qa.all("[data-account-row]").find((r) => /Personal/.test(r.textContent)), "the Personal row");
row.querySelector("[data-open-details]").click();
const sheet = await qa.waitDialog("Account details");
await qa.press("Server", sheet);
const host = await qa.wait(() => qa.q('[role=group][aria-labelledby=as-incoming] input[aria-label=Host]', sheet), "the host field");
host.focus();
const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
set.call(host, "mail.example.test");
host.dispatchEvent(new Event("input", { bubbles: true }));
(await qa.wait(() => qa.button("Test", qa.q(".as-foot", sheet)), "the Test button")).click();
const res = await qa.wait(() => qa.q("[data-test-result=failed]", sheet), "the failed result");
const foot = qa.q(".as-foot", sheet).getBoundingClientRect();
const r = res.getBoundingClientRect();
qa.expect(r.height > 20 && r.bottom <= foot.top + 1 && foot.top - r.bottom < 40, `result not pinned above the footer ${JSON.stringify([r.top, r.bottom, foot.top])}`);
qa.expect(!qa.q(".as-scroll [data-test-result]", sheet), "the result is inside the scrolling form");
const pw = qa.q("#as-password", sheet);
qa.expect(pw.getAttribute("aria-invalid") === "true", "the password field is not marked");
qa.expect(getComputedStyle(pw).borderTopColor !== getComputedStyle(host).borderTopColor, "the red outline is not drawn");
qa.expect(!qa.button("Save anyway", sheet), "a Save anyway button is offered");
qa.expect(qa.button("Save", qa.q(".as-foot", sheet)).disabled, "Save is not disabled");
return { pinGap: Math.round(foot.top - r.bottom) };
