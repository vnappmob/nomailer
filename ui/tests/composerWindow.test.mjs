// Unit tests for the composer window helpers; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  draftIdFromSearch,
  failPending,
  finishPending,
  imageFiles,
  imageName,
  isSupportedImage,
  startPending,
  windowTitle,
} from "../src/lib/composerWindow.ts";

test("the draft comes from the window's address, and nothing else is accepted", () => {
  assert.equal(draftIdFromSearch("?window=composer&draft=42"), 42);
  assert.equal(draftIdFromSearch("?window=composer"), null);
  assert.equal(draftIdFromSearch("?draft=0"), null);
  assert.equal(draftIdFromSearch("?draft=-3"), null);
  assert.equal(draftIdFromSearch("?draft=1e3"), null);
  assert.equal(draftIdFromSearch("?draft=12abc"), null);
});

test("the title is the subject, or New message", () => {
  assert.equal(windowTitle("  Plan for Saturday "), "Plan for Saturday");
  assert.equal(windowTitle("   "), "New message");
});

test("a reply or forward window is titled Re: or Fwd: and the original subject (G5)", () => {
  assert.equal(windowTitle("Re: Quarterly planning", true), "Re: Quarterly planning");
  assert.equal(windowTitle("RE: Re: Quarterly planning", true), "Re: Quarterly planning");
  assert.equal(windowTitle("Fwd: Site photos", true), "Fwd: Site photos");
  assert.equal(windowTitle("FW: Site photos", true), "Fwd: Site photos");
  assert.equal(windowTitle("Re: ", true), "Re: (no subject)");
  // Without a quote it is a new message, whatever the subject says.
  assert.equal(windowTitle("Re: something", false), "Re: something");
});

test("only raster image types are accepted", () => {
  for (const t of ["image/png", "image/jpeg", "image/gif", "image/webp", "IMAGE/PNG"]) assert.equal(isSupportedImage(t), true);
  for (const t of ["image/svg+xml", "text/html", "application/pdf", "", "constructor"]) assert.equal(isSupportedImage(t), false);
});

test("pasted images are numbered, inserted ones keep their name", () => {
  assert.equal(imageName("image/png", "image.png", []), "image.png");
  assert.equal(imageName("image/png", "image.png", ["image.png"]), "image-2.png");
  assert.equal(imageName("image/png", null, ["image.png", "Image-2.png"]), "image-3.png");
  assert.equal(imageName("image/jpeg", "site photo.JPEG", []), "site photo.jpg");
  assert.equal(imageName("image/svg+xml", "logo.svg", []), null);
});

test("images are picked out of a paste", () => {
  const file = (name) => ({ name });
  const items = [
    { kind: "string", type: "text/plain", getAsFile: () => null },
    { kind: "file", type: "image/png", getAsFile: () => file("a") },
    { kind: "file", type: "application/zip", getAsFile: () => file("b") },
    { kind: "file", type: "image/gif", getAsFile: () => null },
    { kind: "file", type: "image/webp", getAsFile: () => file("c") },
  ];
  assert.deepEqual(imageFiles(items).map((f) => f.name), ["a", "c"]);
});

test("pending attachments are added, failed and finished by key", () => {
  let list = startPending([], 1, "a.png", 10);
  list = startPending(list, 2, "b.png", 20);
  list = failPending(list, 2, "Too big");
  assert.deepEqual(list.map((p) => [p.key, p.state, p.error]), [[1, "adding", undefined], [2, "failed", "Too big"]]);
  assert.deepEqual(finishPending(list, 1).map((p) => p.key), [2]);
});

test("an inline reply or forward is headed by the original subject (ux-02 F22)", async () => {
  const { replyHeading } = await import("../src/lib/composerWindow.ts");
  assert.equal(replyHeading("Re: Plans", false), null);
  assert.deepEqual(replyHeading("Re: Plans", true), { verb: "Replying to", subject: "Plans" });
  assert.deepEqual(replyHeading("RE: Re: Plans", true), { verb: "Replying to", subject: "Plans" });
  assert.deepEqual(replyHeading("Fwd: Plans", true), { verb: "Forwarding", subject: "Plans" });
  assert.deepEqual(replyHeading("FW: Plans", true), { verb: "Forwarding", subject: "Plans" });
  assert.deepEqual(replyHeading("Re: ", true), { verb: "Replying to", subject: "(no subject)" });
  assert.deepEqual(replyHeading("Plans", true), { verb: "Replying to", subject: "Plans" });
});
