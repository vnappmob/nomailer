/**
 * Cleaning of HTML pasted into the composer, and the plain-text form of the
 * paste options (card ux-94, D93; "Composer toolbar and editing at Outlook
 * level" in docs/02-architecture.md). Pure string work, so it runs under the
 * Node test runner. This is not a sanitizer: the editor's schema keeps what
 * it can represent and the core's `sanitize_composed` decides what is sent
 * (invariant 7). It removes what Word and Outlook put on the clipboard and
 * no message needs, so that it does not reach the editor at all.
 */

import type { JSONContent } from "@tiptap/core";

/** Elements removed with everything inside them. */
const WITH_CONTENT = /<(head|style|script|title|xml)\b[^>]*>[\s\S]*?<\/\1\s*>/gi;
/** Void elements of a document head. */
const HEAD_VOID = /<(?:meta|link|base)\b[^>]*>/gi;
/** A conditional comment, `<!--[if …]> … <![endif]-->`, with what it hides. */
const CONDITIONAL = /<!--\[if[^\]]*\]>[\s\S]*?<!\[endif\]-->/gi;
/** Any other comment, including Word's `<!--[if !supportLists]-->` markers, whose content between stays. */
const COMMENT = /<!--[\s\S]*?-->/g;
/** A downlevel-revealed marker, `<![if …]>` or `<![endif]>`; what is between stays. */
const DOWNLEVEL = /<!\[(?:if[^\]]*|endif)\]>/gi;
/** `<?xml …?>` and `<?xml:namespace … />`. */
const XML_DECL = /<\?xml[^>]*>/gi;
/** Tags of Office namespaces (`o:p`, `w:sdt`, `v:shape`, `m:oMath`, `st1:place`); their text stays. */
const OFFICE_TAG = /<\/?(?:o|w|v|m|st1):[a-z][^>]*>/gi;
/** A `class` attribute in any quoting. */
const CLASS_ATTR = /\sclass\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'>]+)/gi;
/** A `style` attribute in any quoting, with its value captured. */
const STYLE_ATTR = /\sstyle\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))/gi;

/** A style attribute's value without `mso-` declarations; "" when nothing is left. */
export function withoutMsoStyles(style: string): string {
  return style
    .split(";")
    .map((d) => d.trim())
    .filter((d) => d !== "" && !/^mso-/i.test(d.split(":")[0]?.trim() ?? ""))
    .join("; ");
}

/** Removes Word and Outlook markup from pasted HTML; other HTML passes almost unchanged. */
export function cleanPastedHtml(html: string): string {
  let out = html.replace(CONDITIONAL, "").replace(COMMENT, "").replace(DOWNLEVEL, "");
  out = out.replace(XML_DECL, "").replace(WITH_CONTENT, "").replace(HEAD_VOID, "").replace(OFFICE_TAG, "");
  out = out.replace(CLASS_ATTR, "");
  out = out.replace(STYLE_ATTR, (_m, dq: string | undefined, sq: string | undefined, bare: string | undefined) => {
    const quote = sq !== undefined ? "'" : '"';
    const kept = withoutMsoStyles(dq ?? sq ?? bare ?? "");
    return kept === "" ? "" : ` style=${quote}${kept}${quote}`;
  });
  return out;
}

/** The editor content of "Keep text only": one paragraph per line, blank lines kept as empty paragraphs. */
export function textParagraphs(text: string): JSONContent[] {
  const lines = text.replace(/\r\n?/g, "\n").replace(/\n$/, "").split("\n");
  return lines.map((line) => (line === "" ? { type: "paragraph" } : { type: "paragraph", content: [{ type: "text", text: line }] }));
}
