/**
 * Plain text in the composer (card ux-97, D96; screens
 * `cmpx-plain-text-confirm` and `cmpx-plain-text`). Pure helpers on the
 * editor's JSON, so the Node test runner checks them.
 *
 * A message in plain text holds one paragraph per line: the core sends each
 * paragraph as a line, an empty paragraph as an empty line, and nothing
 * else (`plain_draft_text`). Switching converts the body once:
 * - paragraphs and headings keep their text, with an empty line between
 *   blocks;
 * - a link becomes "text <address>";
 * - a table becomes one line per row, its cells joined with " | ";
 * - list items start with "- " or their number, quotes with "> ";
 * - the signature comes after a line "-- ", its lines together;
 * - pictures leave the text; the composer attaches them.
 */

/** The smallest shape of an editor node these helpers read. */
export interface PlainNode {
  type?: string;
  text?: string;
  attrs?: Record<string, unknown>;
  marks?: Array<{ type: string; attrs?: Record<string, unknown> }>;
  content?: PlainNode[];
}

/** A picture taken out of the body, with its `data:` source. */
export interface PlainPicture {
  src: string;
  alt: string | null;
}

/** What switching loses, for the confirmation's list. */
export interface PlainLosses {
  /** Bold, colours, fonts, sizes, headings, lists or alignment. */
  formatting: boolean;
  tables: number;
  links: number;
  pictures: number;
  /** Remote pictures of the original, which cannot be attached (card ux-134). */
  remotePictures: number;
}

/** The line between the message and the original of a reply or forward. */
export const ORIGINAL_RULE = "________________________________";

/** The line before the signature (the usual signature separator, dash dash space). */
export const SIGNATURE_RULE = "-- ";

const FORMAT_MARKS = new Set(["bold", "italic", "underline", "strike", "textStyle", "highlight", "code", "subscript", "superscript"]);

function linkText(text: string, href: string): string {
  const address = href.toLowerCase().startsWith("mailto:") ? href.slice(7).split("?")[0] ?? "" : href;
  if (address === "" || text.trim() === address || text.trim() === href) return text;
  return `${text} <${address}>`;
}

/** The lines of a block's inline content; a hard break starts a new line. */
function inlineLines(node: PlainNode, pictures: PlainPicture[]): string[] {
  const lines: string[] = [""];
  // Text of one link is gathered, so its address follows the whole link.
  let link: { href: string; text: string } | null = null;
  const flush = () => {
    if (link) lines[lines.length - 1] += linkText(link.text, link.href);
    link = null;
  };
  for (const child of node.content ?? []) {
    if (child.type === "text") {
      const href = child.marks?.find((m) => m.type === "link")?.attrs?.href;
      if (typeof href === "string" && href !== "") {
        if (link && link.href !== href) flush();
        link ??= { href, text: "" };
        link.text += child.text ?? "";
      } else {
        flush();
        lines[lines.length - 1] += child.text ?? "";
      }
    } else if (child.type === "hardBreak") {
      flush();
      lines.push("");
    } else if (child.type === "image") {
      flush();
      takePicture(child, pictures);
    } else {
      flush();
      lines[lines.length - 1] += textOf(child);
    }
  }
  flush();
  return lines;
}

/** Adds a picture the message carries; a remote one of the original has no `src` and goes. */
function takePicture(node: PlainNode, pictures: PlainPicture[]) {
  const { src, alt } = node.attrs ?? {};
  if (typeof src !== "string" || src === "") return;
  pictures.push({ src, alt: typeof alt === "string" && alt !== "" ? alt : null });
}

/** All text of a node, without line breaks. */
function textOf(node: PlainNode): string {
  if (node.type === "text") return node.text ?? "";
  if (node.type === "hardBreak") return " ";
  return (node.content ?? []).map(textOf).join("");
}

/** The lines of one block, without empty lines around it. */
function blockLines(node: PlainNode, pictures: PlainPicture[]): string[] {
  switch (node.type) {
    case "paragraph":
    case "heading":
      return inlineLines(node, pictures);
    case "image":
      takePicture(node, pictures);
      return [];
    case "horizontalRule":
      return [ORIGINAL_RULE];
    case "codeBlock":
      return textOf(node).split("\n");
    case "blockquote":
      return childLines(node, pictures).map((l) => (l === "" ? ">" : `> ${l}`));
    case "bulletList":
    case "orderedList": {
      const start = typeof node.attrs?.start === "number" ? node.attrs.start : 1;
      const out: string[] = [];
      (node.content ?? []).forEach((item, i) => {
        const marker = node.type === "bulletList" ? "- " : `${start + i}. `;
        childLines(item, pictures, false).forEach((l, k) => out.push(k === 0 ? marker + l : " ".repeat(marker.length) + l));
      });
      return out;
    }
    case "table":
      // One line per row; empty cells at the end of a row and empty rows leave nothing.
      return (node.content ?? []).flatMap((row) => {
        const cells = (row.content ?? []).map((cell) =>
          (cell.content ?? [])
            .flatMap((b) => blockLines(b, pictures))
            .filter((l) => l.trim() !== "")
            .join(" "),
        );
        while (cells.length > 0 && cells[cells.length - 1]!.trim() === "") cells.pop();
        return cells.length > 0 ? [cells.join(" | ")] : [];
      });
    default:
      return node.content ? childLines(node, pictures) : [textOf(node)];
  }
}

/** The lines of a node's child blocks, with an empty line between them when `spaced`. */
function childLines(node: PlainNode, pictures: PlainPicture[], spaced = true): string[] {
  return joinBlocks((node.content ?? []).map((b) => blockLines(b, pictures)), spaced);
}

function isBlank(lines: string[]): boolean {
  return lines.every((l) => l.trim() === "");
}

/** Joins blocks' lines; empty blocks only separate. */
function joinBlocks(blocks: string[][], spaced: boolean): string[] {
  const out: string[] = [];
  let gap = false;
  for (const lines of blocks) {
    if (isBlank(lines)) {
      gap = out.length > 0;
      continue;
    }
    if (out.length > 0 && (spaced || gap)) out.push("");
    out.push(...lines);
    gap = false;
  }
  return out;
}

/** One paragraph per line. */
export function linesToContent(lines: string[]): PlainNode[] {
  const content = lines.map((l): PlainNode => (l === "" ? { type: "paragraph" } : { type: "paragraph", content: [{ type: "text", text: l }] }));
  return content.length > 0 ? content : [{ type: "paragraph" }];
}

export interface PlainConversion {
  lines: string[];
  pictures: PlainPicture[];
}

/**
 * Converts the body for "Switch to plain text". `signature` is the range of
 * top-level blocks `[from, to)` that hold the signature, when there is one.
 */
export function toPlainText(content: PlainNode[], signature: { from: number; to: number } | null = null): PlainConversion {
  const pictures: PlainPicture[] = [];
  const blocks: string[][] = [];
  content.forEach((node, i) => {
    if (signature && i === signature.from) {
      const sig = joinBlocks(content.slice(signature.from, signature.to).map((b) => blockLines(b, pictures)), false);
      if (sig.length > 0) blocks.push([SIGNATURE_RULE, ...sig]);
    }
    if (signature && i >= signature.from && i < signature.to) return;
    blocks.push(blockLines(node, pictures));
  });
  return { lines: joinBlocks(blocks, true), pictures };
}

/**
 * True when a body in plain text holds something other than lines: a mark,
 * a picture or a block other than a paragraph (a paste, a shortcut).
 */
export function needsPlainCleanup(content: PlainNode[]): boolean {
  return content.some(
    (b) => b.type !== "paragraph" || (b.content ?? []).some((c) => (c.type !== "text" && c.type !== "hardBreak") || (c.marks?.length ?? 0) > 0),
  );
}

/**
 * Makes a body in plain text lines again after a paste or a shortcut: a
 * paragraph stays one paragraph (its hard breaks become lines), other blocks
 * become their lines, with no empty lines added.
 */
export function cleanPlainContent(content: PlainNode[]): PlainConversion {
  const pictures: PlainPicture[] = [];
  const lines = content.flatMap((b) => {
    const l = blockLines(b, pictures);
    return b.type === "paragraph" ? l : l.length > 0 ? l : [];
  });
  return { lines, pictures };
}

/** What switching would lose, for the confirmation. */
export function plainLosses(content: PlainNode[]): PlainLosses {
  const losses: PlainLosses = { formatting: false, tables: 0, links: 0, pictures: 0, remotePictures: 0 };
  const hrefs = new Set<string>();
  const walk = (node: PlainNode) => {
    if (node.type === "table") losses.tables += 1;
    if (node.type === "image") losses[node.attrs?.original ? "remotePictures" : "pictures"] += 1;
    if (["heading", "bulletList", "orderedList", "blockquote", "codeBlock"].includes(node.type ?? "")) losses.formatting = true;
    const align = node.attrs?.textAlign;
    if (typeof align === "string" && align !== "left" && align !== "") losses.formatting = true;
    for (const m of node.marks ?? []) {
      if (m.type === "link" && typeof m.attrs?.href === "string") hrefs.add(m.attrs.href);
      else if (FORMAT_MARKS.has(m.type)) losses.formatting = true;
    }
    for (const c of node.content ?? []) walk(c);
  };
  for (const n of content) walk(n);
  losses.links = hrefs.size;
  return losses;
}

/** The list in the confirmation (screen `cmpx-plain-text-confirm`). */
export function lossLines(l: PlainLosses): string[] {
  const out: string[] = [];
  if (l.formatting) out.push("bold, colours, fonts and sizes");
  if (l.tables > 0) out.push(`${l.tables === 1 ? "1 table" : `${l.tables} tables`} (its text is kept, one row per line)`);
  if (l.links > 0) out.push("links (the address is kept after the text)");
  if (l.pictures > 0) out.push(`${l.pictures === 1 ? "1 picture" : `${l.pictures} pictures`} (attached to the message instead)`);
  if (l.remotePictures > 0) out.push(`${l.remotePictures === 1 ? "1 linked picture" : `${l.remotePictures} linked pictures`} of the original`);
  return out;
}

const PICTURE_TYPES: Record<string, string> = { "image/png": "png", "image/jpeg": "jpg", "image/gif": "gif", "image/webp": "webp" };

/** The bytes and a file name of a `data:` picture, or null for any other source. */
export function pictureFile(p: PlainPicture, n: number): { name: string; data: Uint8Array } | null {
  const m = /^data:([a-z/+.-]+);base64,(.*)$/is.exec(p.src);
  if (!m) return null;
  const ext = PICTURE_TYPES[m[1]!.toLowerCase()];
  if (!ext) return null;
  const binary = atob(m[2]!.replace(/\s+/g, ""));
  const data = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) data[i] = binary.charCodeAt(i);
  const base = (p.alt ?? `Picture ${n}`).replace(/[\\/:*?"<>|\u0000-\u001f]+/g, " ").trim().slice(0, 60) || `Picture ${n}`;
  return { name: `${base}.${ext}`, data };
}
