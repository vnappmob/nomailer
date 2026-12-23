// Pictures wider than the reading pane are shown at the pane's width (card
// ux-136). The frame style does this for a plain picture (`max-width`); this
// covers what a style rule cannot do without breaking other mail: a picture
// with a stated height, which would be squeezed, and one in a table, where a
// `max-width` in percent lets the table shrink pictures that fit. Only the
// view changes: the message is not altered, and a wider pane shows more of it.

/** The pictures made smaller, with the `style` attribute each had before. */
export type Fitted = Map<HTMLImageElement, string | null>;

/** Gives the pictures back the size the message states. */
export function restorePictures(fitted: Fitted): void {
  for (const [img, style] of fitted) restore(img, style);
  fitted.clear();
}

function restore(img: HTMLImageElement, style: string | null): void {
  if (style === null) img.removeAttribute("style");
  else img.setAttribute("style", style);
}

/**
 * The width a picture may take, or null to leave it. `left` and `right` are
 * its edges, `start` and `end` those of the text; all in one unit. A picture
 * that begins past the middle is left: the layout around it is too wide, not
 * the picture.
 */
export function pictureRoom(left: number, right: number, start: number, end: number): number | null {
  if (right <= end + 1) return null;
  const room = end - Math.max(left, start);
  return room >= (end - start) / 2 ? room : null;
}

/**
 * Makes the pictures that stick out of a message's document as wide as the
 * room they have, keeping their proportions. A picture in a table that stays
 * wider than the pane all the same (a fixed-width newsletter) keeps its size.
 */
export function fitPictures(doc: Document, fitted: Fitted): void {
  const root = doc.documentElement;
  const view = doc.defaultView;
  if (!view || !doc.body || root.scrollWidth <= root.clientWidth) return;
  const added: HTMLImageElement[] = [];
  for (const img of Array.from(doc.images)) {
    if (fitted.has(img)) continue;
    const before = img.getBoundingClientRect();
    const page = root.getBoundingClientRect();
    if (before.right <= page.right + 1) continue;
    const style = img.getAttribute("style");
    img.style.setProperty("box-sizing", "border-box", "important");
    const box = img.getBoundingClientRect();
    // Styles are written in the message's own pixels; the text zoom scales the boxes.
    const own = parseFloat(view.getComputedStyle(img).width);
    const scale = own > 0 ? box.width / own : 1;
    const body = doc.body.getBoundingClientRect();
    const padding = view.getComputedStyle(doc.body);
    const start = Math.max(page.left, body.left + parseFloat(padding.paddingLeft) * scale);
    const end = Math.min(page.right, body.right - parseFloat(padding.paddingRight) * scale);
    const room = pictureRoom(box.left, box.right, start, end);
    if (room === null) {
      restore(img, style);
      continue;
    }
    img.style.setProperty("max-width", `${Math.floor(room / scale)}px`, "important");
    img.style.setProperty("min-width", "0", "important");
    img.style.setProperty("height", "auto", "important");
    fitted.set(img, style);
    added.push(img);
  }
  const edge = root.getBoundingClientRect().right + 1;
  for (const img of added) {
    let table = img.closest("table");
    while (table && table.getBoundingClientRect().right <= edge) table = table.parentElement?.closest("table") ?? null;
    if (!table) continue;
    restore(img, fitted.get(img) ?? null);
    fitted.delete(img);
  }
}
