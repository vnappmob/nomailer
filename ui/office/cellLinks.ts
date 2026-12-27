/** The links of the cells of a sheet, as the reader lists them. */
export interface CellLink {
  row: number;
  col: number;
  lastRow: number;
  lastCol: number;
  url: string | null;
  location: string | null;
}

/** The sheet (null: the one shown) and the first cell of a place such as `'Q3 plan'!B5:C9` or `#Rates!B3`; null for a defined name. */
export function placeInFile(location: string): { sheet: string | null; row: number; col: number } | null {
  const m = /^#?(?:(?:'((?:[^']|'')+)'|([^'!]+))!)?\$?([A-Za-z]{1,3})\$?([1-9]\d{0,6})(?::.*)?$/.exec(location.trim());
  if (!m) return null;
  const col = [...m[3].toUpperCase()].reduce((n, c) => n * 26 + c.charCodeAt(0) - 64, 0) - 1;
  return { sheet: m[1]?.replaceAll("''", "'") ?? m[2] ?? null, row: Number(m[4]) - 1, col };
}
