// Which pictures of a message are made smaller, and how wide they may be (card ux-136).
import assert from "node:assert/strict";
import { test } from "node:test";
import { pictureRoom } from "../src/lib/fitPictures.ts";

test("a picture that fits is left alone", () => {
  assert.equal(pictureRoom(28, 628, 28, 628), null);
  assert.equal(pictureRoom(28, 628.6, 28, 628), null, "a rounding pixel is no overflow");
});

test("a picture that sticks out takes the room up to the text's edge", () => {
  assert.equal(pictureRoom(28, 3028, 28, 628), 600);
  assert.equal(pictureRoom(68, 3068, 28, 628), 560, "from where it begins");
  assert.equal(pictureRoom(-40, 3000, 28, 628), 600, "never wider than the text");
});

test("a picture that begins past the middle is the layout's fault, not its own", () => {
  assert.equal(pictureRoom(400, 900, 28, 628), null);
});
