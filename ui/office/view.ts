/** What the frame of the window knows of the view in it; the three views expose it. */

/** Sizes that the zoom buttons and keys step through. */
const STEPS = [10, 25, 50, 75, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400];

const LARGEST = 400;
export const clampZoom = (percent: number, most = LARGEST): number => Math.min(most, Math.max(10, Math.round(percent)));

/** The next size above (1) or below (-1) `percent`, up to `most`. */
export function nextZoom(percent: number, dir: 1 | -1, most = LARGEST): number {
  if (dir > 0) return Math.min(most, STEPS.find((s) => s > percent) ?? LARGEST);
  return STEPS.findLast((s) => s < percent) ?? 10;
}

/** The pixels of one page that is drawn: 512 MB, enough for A3 at the largest size on a Retina display. */
const PAGE_PIXELS = 128_000_000;
/** The largest size of a page so many CSS pixels wide and high at 100 %. */
export function mostZoom(width: number, height: number, dpr: number): number {
  const area = width * height * dpr * dpr;
  return area > 0 ? Math.max(10, Math.min(LARGEST, Math.floor(Math.sqrt(PAGE_PIXELS / area) * 100))) : LARGEST;
}

export interface FindState {
  query: string;
  /** Matches found so far, and the current one from 0; -1 before the first. */
  hits: number;
  index: number;
  /** There are more than were counted. */
  more: boolean;
  /** Still searching: "No matches" is not said yet. */
  busy: boolean;
}

export interface Stat {
  label: string;
  text: string;
}

export interface View {
  /** The size of the file in percent of its opening size on screen. */
  percent: number;
  /** The largest it can have, 400 for all but very large pages. */
  most: number;
  zoomTo(percent: number): void;
  /** Back to the size the file opened with. */
  zoomReset(): void;
  find: FindState;
  openFind(): void;
  search(query: string): void;
  nextHit(dir: 1 | -1): void;
  closeFind(): void;
  /** Focus into the content. */
  focus(): void;
  /** "Page 1 of 4"; empty for a workbook. */
  place: string;
  /** The file is longer than what the engine shows of it. */
  cut: boolean;
  /** That the layout can differ from the program the file is for. */
  note: string;
  /** Sheets that can be shown; empty for the others. */
  sheets: string[];
  sheet: number;
  showSheet(index: number): void;
  stats: Stat[];
}

/** "Page 1 of 4"; of a file shown in part the total is not known, only that it is more ("Slide 1 of 2000+"). */
export const placeText = (what: "Page" | "Slide", index: number, count: number, cut: boolean): string => (count ? `${what} ${index + 1} of ${count}${cut ? "+" : ""}` : "");

/** "3 of 9", "No matches" or nothing. */
export function countText(find: FindState): string {
  if (!find.query.trim()) return "";
  if (!find.hits) return find.busy ? "" : "No matches";
  return `${find.index + 1} of ${find.hits}${find.more ? "+" : ""}`;
}
