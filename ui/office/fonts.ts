/**
 * The fonts that stand in for Calibri and Cambria (and, until the engine can leave them out, for
 * Arial, Times New Roman and Courier New). They come from the reader; a face is loaded when a text
 * first needs it, and the pages are then painted again.
 */
import { registerFonts } from "amba-office-render";
import { read } from "./host";

interface Face {
  face: number;
  family: string;
  weight: number;
  italic: boolean;
}

/** How long the first paint of a workbook waits for its font. */
const PRELOAD_MS = 800;

const listeners = new Set<() => void>();
const loading = new Map<number, Promise<void>>();
const seen = new Set<string>();
let faces: Promise<Face[]> | null = null;

async function load(f: Face): Promise<void> {
  const data = await read<ArrayBuffer>("font", { face: f.face });
  await registerFonts([{ family: f.family, weight: f.weight, italic: f.italic, data }]);
}

async function loadWhere(wanted: (f: Face) => boolean): Promise<void> {
  try {
    const fresh = (await (faces ??= read<Face[]>("fontFaces"))).filter((f) => wanted(f) && !loading.has(f.face));
    if (!fresh.length) return;
    for (const f of fresh) loading.set(f.face, load(f));
    await Promise.all(fresh.map((f) => loading.get(f.face)));
    repaint();
  } catch {
    // The system's own font stays.
  }
}

/** Draws what is on the screen again. */
export function repaint(): void {
  for (const cb of [...listeners]) cb();
}

export function onFontsLoaded(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Starts loading the families a CSS font names, as far as there are any. */
export function requestFonts(cssFont: string): void {
  if (seen.has(cssFont)) return;
  seen.add(cssFont);
  const names = cssFont.replace(/["']/g, "").toLowerCase();
  void loadWhere((f) => names.includes(f.family.toLowerCase()));
}

export async function preloadFonts(): Promise<void> {
  const first = loadWhere((f) => f.family === "Carlito" && !f.italic);
  await Promise.race([first, new Promise((done) => setTimeout(done, PRELOAD_MS))]);
}
