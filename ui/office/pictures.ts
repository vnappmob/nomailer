/**
 * The pictures of a file, held within a budget (card ux-142, D120).
 *
 * A small file can hold pictures that take gigabytes once decoded. The packages decode every
 * picture of a page with `createImageBitmap` and keep it; this takes that function's place in the
 * window. A picture that says it is too large, or does not say its size, is refused, which leaves
 * its place blank. The others are decoded one at a time and kept no larger than a screen can show.
 * When all of them pass the budget, those not drawn for the longest time shrink, and one that is
 * drawn again is decoded again.
 */
import { decodedAt, pictureSize, type Size } from "./pictureSize";

const MP = 1_000_000;
/** Larger ones are not decoded at all: about the largest photo a phone takes in its usual mode. */
export const MAX_PICTURE = 55 * MP;
/** What one picture keeps, and all together, in pixels of 4 bytes. */
export const KEPT = 6 * MP;
export const BUDGET = 64 * MP;
/** What stays of a picture that made room. */
const SMALL = MP / 16;
/** One picture gets at most this part of what is free. */
const SHARE = 4;
/** One drawn this recently is on the screen, and does not make room. */
const RECENT_MS = 2000;

type Canvas = HTMLCanvasElement & { close?: () => void };

interface Picture {
  canvas: WeakRef<Canvas>;
  data: Blob;
  says: Size;
  full: number;
  px: number;
  drawn: number;
  waking: boolean;
}

const pictures = new Set<Picture>();
const size = (side: "width" | "height") => Object.getOwnPropertyDescriptor(HTMLCanvasElement.prototype, side)!;

function resize(canvas: Canvas, width: number, height: number): void {
  size("width").set!.call(canvas, width);
  size("height").set!.call(canvas, height);
}

function held(): number {
  let sum = 0;
  for (const p of pictures) {
    if (p.canvas.deref()) sum += p.px;
    else pictures.delete(p);
  }
  return sum;
}

function draw(p: Picture, from: CanvasImageSource & { width: number; height: number }, px: number): void {
  const canvas = p.canvas.deref();
  if (!canvas) return;
  const scale = Math.min(1, Math.sqrt(px / (from.width * from.height)));
  const [width, height] = px ? [Math.max(1, Math.round(from.width * scale)), Math.max(1, Math.round(from.height * scale))] : [0, 0];
  resize(canvas, width, height);
  p.px = width * height;
  const to = px ? canvas.getContext("2d") : null;
  if (!to) return;
  to.imageSmoothingQuality = "high";
  to.drawImage(from, 0, 0, width, height);
}

/**
 * What `p` may keep of `px`, after the pictures that are not on the screen made room. Never more
 * than a part of what is free, so that a page of many large pictures still shows all of them.
 */
function room(px: number, p: Picture): number {
  let free = BUDGET - held() + p.px;
  const idle = [...pictures].filter((q) => q !== p && !q.waking && performance.now() - q.drawn > RECENT_MS).sort((a, b) => a.drawn - b.drawn);
  for (const left of [SMALL, 0]) {
    for (const q of idle) {
      if (free >= px * SHARE) return px;
      if (q.px <= left) continue;
      free += q.px;
      shrink(q, left);
      free -= q.px;
    }
  }
  return Math.max(0, Math.min(px, free / SHARE));
}

function shrink(p: Picture, px: number): void {
  const canvas = p.canvas.deref();
  if (!canvas || !px) return draw(p, { width: 1, height: 1 } as HTMLCanvasElement, 0);
  const copy = document.createElement("canvas");
  const [width, height] = [size("width").get!.call(canvas) as number, size("height").get!.call(canvas) as number];
  const scale = Math.min(1, Math.sqrt(px / (width * height)));
  resize(copy, Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale)));
  copy.getContext("2d")?.drawImage(canvas, 0, 0, copy.width, copy.height);
  draw(p, copy, px);
  resize(copy, 0, 0);
}

/** Milliseconds between two pictures for each million pixels of the first, from `LARGE` on. */
const PAUSE_MS = 3;
/** More pixels than most photos have, so that a page of photos waits for nothing. */
const LARGE = 25 * MP;

/**
 * One at a time: each takes the memory of the whole picture for a moment, and the web view gives it
 * back a little later, so the next one waits after a large one.
 */
let last: Promise<unknown> = Promise.resolve();
let decoded = 0;
function inTurn<T>(work: () => Promise<T>): Promise<T> {
  const done = last.then(work);
  last = done
    .catch(() => {})
    .then(() => {
      const pause = decoded < LARGE ? 0 : (decoded / MP) * PAUSE_MS;
      decoded = 0;
      return pause ? new Promise((next) => setTimeout(next, pause)) : undefined;
    });
  return done;
}

/** Puts `decode` behind the budget. `repaint` draws what is on the screen again. */
export function boundedDecoder(decode: (data: Blob, options?: ImageBitmapOptions) => Promise<ImageBitmap>, repaint: () => void): (data: Blob) => Promise<Canvas> {
  async function fill(p: Picture): Promise<void> {
    const bitmap = await decode(p.data, decodedAt(p.says, KEPT));
    try {
      // The decoder has the last word on the size.
      const px = bitmap.width * bitmap.height;
      decoded = p.full;
      if (!px || px > MAX_PICTURE) throw new Error("the picture is too large");
      draw(p, bitmap, room(Math.min(px, KEPT), p));
    } finally {
      bitmap.close();
    }
  }

  /** Decodes a picture again that is drawn after it made room, if that shows more of it. */
  function wake(p: Picture): void {
    if (p.waking || p.px >= Math.min(p.full, KEPT) * 0.9) return;
    p.waking = true;
    void inTurn(async () => {
      const before = p.px;
      if (!pictures.has(p) || !p.canvas.deref() || room(Math.min(p.full, KEPT), p) <= before * 2) return;
      await fill(p);
      if (p.px > before) repaint();
    })
      .catch(() => {})
      .finally(() => (p.waking = false));
  }

  return async (data) => {
    const says = pictureSize(new Uint8Array(await data.arrayBuffer()));
    if (!says || says.width * says.height > MAX_PICTURE) throw new Error("the picture is not drawn");
    return inTurn(async () => {
      const canvas: Canvas = document.createElement("canvas");
      const p: Picture = { canvas: new WeakRef(canvas), data, says, full: says.width * says.height, px: 0, drawn: performance.now(), waking: false };
      await fill(p);
      pictures.add(p);
      // The painter reads the width each time it draws the picture.
      Object.defineProperty(canvas, "width", {
        get(this: Canvas) {
          p.drawn = performance.now();
          wake(p);
          return size("width").get!.call(this) as number;
        },
      });
      canvas.close = () => {
        pictures.delete(p);
        resize(canvas, 0, 0);
      };
      return canvas;
    });
  };
}

export function installPictures(repaint: () => void): void {
  const decode = globalThis.createImageBitmap.bind(globalThis);
  globalThis.createImageBitmap = boundedDecoder((data, options) => decode(data, options), repaint) as unknown as typeof createImageBitmap;
}
