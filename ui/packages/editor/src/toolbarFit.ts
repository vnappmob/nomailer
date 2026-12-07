/**
 * Which groups of the composer's formatting toolbar move into More when the
 * toolbar is too narrow, and what More's menu then holds (card ux-94, D93;
 * "Composer window" in docs/06-design-system.md). Pure: the widths are the
 * toolbar's fixed CSS widths, kept here and set on the toolbar as custom
 * properties, so the result does not depend on fonts or on measuring.
 */

/** Fixed widths of the toolbar's parts, in CSS pixels. `Composer.svelte` sets them as `--tb-*` properties. */
export const TOOLBAR = {
  /** Left and right padding of the toolbar, each. */
  padding: 8,
  gap: 2,
  button: 26,
  /** A button with a caret: Align, Table, Signature. */
  wide: 36,
  /** A separator with its margins. */
  sep: 5,
  styles: 80,
  font: 104,
  size: 44,
} as const;

/** The groups that can leave the bar, in the order they leave. */
export type FoldGroup = "insert" | "table" | "styles";
export const FOLD_ORDER: ReadonlyArray<FoldGroup> = ["insert", "table", "styles"];

/** The widths of the bar's items, group by group, with the given groups gone. */
function groupWidths(hidden: ReadonlySet<FoldGroup>, inTable: boolean): number[][] {
  const { button: b, wide: w } = TOOLBAR;
  const groups: number[][] = [[b, b]];
  if (!hidden.has("styles")) groups.push([TOOLBAR.styles, TOOLBAR.font, TOOLBAR.size]);
  groups.push([b, b, b, b, b]);
  groups.push([b, b, w]);
  const insert: number[] = [b, b];
  if (!hidden.has("table")) insert.push(...(inTable ? [b, w] : [b]));
  groups.push(insert);
  if (!hidden.has("insert")) groups.push([b, b, w]);
  return groups;
}

/** The bar's width, padding included, with the given groups gone. More is always shown. */
export function toolbarWidth(hidden: ReadonlySet<FoldGroup>, inTable: boolean): number {
  const groups = groupWidths(hidden, inTable);
  const widths = groups.flatMap((g, i) => (i === 0 ? g : [TOOLBAR.sep, ...g]));
  // The free space before More is an item of no width, with a gap on each side.
  widths.push(0, TOOLBAR.button);
  const total = widths.reduce((a, c) => a + c, 0) + TOOLBAR.gap * (widths.length - 1);
  return total + 2 * TOOLBAR.padding;
}

/** The groups to move into More, in the order they leave, until the bar fits in `available` pixels. */
export function foldedGroups(available: number, inTable: boolean): Set<FoldGroup> {
  const hidden = new Set<FoldGroup>();
  for (const group of FOLD_ORDER) {
    if (toolbarWidth(hidden, inTable) <= available + 0.5) break;
    hidden.add(group);
  }
  return hidden;
}

/** An entry of More's menu. */
export type MoreItem =
  | "styles"
  | "font"
  | "size"
  | "strike"
  | "clear"
  | "painter"
  | "outdent"
  | "indent"
  | "insertTable"
  | "tableMenu"
  | "hr"
  | "emoji"
  | "template"
  | "quickText"
  | "signature"
  | "find"
  | "replace"
  | "wordCount"
  | "plainText";

/**
 * More's menu, as sections divided by lines: the moved groups in the order of
 * the bar around More's own items (screen `cmp-toolbar-narrow`).
 */
export function moreSections(hidden: ReadonlySet<FoldGroup>, inTable: boolean): MoreItem[][] {
  const sections: MoreItem[][] = [];
  if (hidden.has("styles")) sections.push(["styles", "font", "size"]);
  sections.push(["strike", "clear", "painter"]);
  sections.push(["outdent", "indent"]);
  const insert: MoreItem[] = [];
  if (hidden.has("table")) insert.push(...(inTable ? (["insertTable", "tableMenu"] as const) : (["insertTable"] as const)));
  sections.push([...insert, "hr", "emoji"]);
  if (hidden.has("insert")) sections.push(["template", "quickText", "signature"]);
  // Find, Replace and Word count, then Switch to plain text, end the menu (card ux-97, screen `cmpx-more-menu`).
  sections.push(["find", "replace", "wordCount"]);
  sections.push(["plainText"]);
  return sections;
}
