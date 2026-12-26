/** Whether a text box, picture or chart lies over a cell (card ux-142): what it shows is then not the cell's. */
import { type GridChart, paintCharts, type SheetGeometry } from "amba-office-render";

/** The longest side of the picture that is looked at, in pixels. */
const MOST = 1024;
/** Beyond any sheet: a drawing can paint outside its own box, so none is left out for where it is. */
const ALL = 1e9;

/** Draws the drawings alone, as the grid does over its cells, and looks for anything within the cell. */
export function covered(geo: SheetGeometry, drawings: GridChart[], row: number, col: number): boolean {
  if (!drawings.length) return false;
  const block = geo.mergeAt(row, col) ?? { firstRow: row, lastRow: row, firstCol: col, lastCol: col };
  const [left, top] = [geo.cols.offset(block.firstCol), geo.rows.offset(block.firstRow)];
  const [width, height] = [geo.cols.offset(block.lastCol + 1) - left, geo.rows.offset(block.lastRow + 1) - top];
  if (width <= 0 || height <= 0) return false;
  const scale = Math.min(1, MOST / width, MOST / height);
  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil(width * scale);
  canvas.height = Math.ceil(height * scale);
  const to = canvas.getContext("2d", { willReadFrequently: true });
  if (!to) return true;
  try {
    const all = { key: "main" as const, x: -ALL, y: -ALL, w: 2 * ALL, h: 2 * ALL, r0: 0, r1: 0, c0: 0, c1: 0, sx: geo.headerW + left, sy: geo.headerH + top };
    paintCharts(to, geo, [all], drawings, scale);
    const { data } = to.getImageData(0, 0, canvas.width, canvas.height);
    for (let alpha = 3; alpha < data.length; alpha += 4) if (data[alpha]) return true;
    return false;
  } catch {
    return true;
  }
}
