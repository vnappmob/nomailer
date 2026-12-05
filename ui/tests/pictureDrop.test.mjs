import assert from "node:assert/strict";
import { test } from "node:test";
import { dropPoint, pictureType } from "../src/lib/pictureDrop.ts";

test("pictureType follows the extension, in any case", () => {
  assert.equal(pictureType("/Users/x/Pictures/Dot.PNG"), "image/png");
  assert.equal(pictureType("/a/b.jpeg"), "image/jpeg");
  assert.equal(pictureType("/a/b.jpg"), "image/jpeg");
  assert.equal(pictureType("/a/b.gif"), "image/gif");
  assert.equal(pictureType("/a/b.webp"), "image/webp");
});

test("pictureType leaves out SVG, message files and names without an extension", () => {
  assert.equal(pictureType("/a/b.svg"), null);
  assert.equal(pictureType("/a/b.eml"), null);
  assert.equal(pictureType("/a/png"), null);
  assert.equal(pictureType("/a/b.png.exe"), null);
});

test("dropPoint keeps macOS points and scales device pixels elsewhere", () => {
  assert.deepEqual(dropPoint({ x: 100, y: 50 }, true, 2), { x: 100, y: 50 });
  assert.deepEqual(dropPoint({ x: 100, y: 50 }, false, 2), { x: 50, y: 25 });
  assert.deepEqual(dropPoint({ x: 100, y: 50 }, false, 0), { x: 100, y: 50 });
});
