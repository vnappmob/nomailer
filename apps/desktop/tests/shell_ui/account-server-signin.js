// Sign-in error (card ux-72): Account details opens on Server, Password first and focused, the error pinned.
const sheet = await qa.waitDialog("Account details");
const tab = await qa.wait(() => qa.button("Server", sheet), "the Server tab");
qa.expect(tab.getAttribute("aria-selected") === "true", "the sheet did not open on Server");
const err = await qa.wait(() => qa.q("[data-signin-error]", sheet), "the pinned error");
qa.expect(!qa.q("[data-signin-banner]", sheet), "the old banner is still drawn");
qa.expect(/Not tried/.test(err.textContent), "SMTP is not marked Not tried");
const pw = await qa.wait(() => qa.q("#as-password", sheet), "the password field");
await qa.wait(() => document.activeElement === pw, "focus on the password field");
qa.expect(pw.getAttribute("aria-invalid") === "true", "the password field is not outlined");
const first = qa.q("[data-change-settings] .af-h", sheet);
qa.expect(first.textContent.trim() === "Sign-in", "the Sign-in group is not first");
const foot = qa.q(".as-foot", sheet).getBoundingClientRect();
const r = err.getBoundingClientRect();
qa.expect(r.bottom <= foot.top + 1 && foot.top - r.bottom < 40, "the error is not pinned above the footer");
return { pinGap: Math.round(foot.top - r.bottom) };
