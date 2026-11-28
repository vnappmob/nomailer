/**
 * Helpers for templates and quick text (card ux-57, D62): merging recipients,
 * finding a typed trigger, filtering the menu and previewing a body. Pure
 * functions, so Node tests can run them; the composer and Settings use them.
 */
import type { Template } from "../bridge";

/** The address inside one entry of a recipient field: `Name <a@b>` or `a@b`. */
function emailOf(entry: string): string {
  const angle = /<([^>]+)>/.exec(entry);
  return (angle?.[1] ?? entry).trim().toLowerCase();
}

/** Splits a recipient field at commas and semicolons outside quotes and angle brackets. */
function entries(field: string): string[] {
  const out: string[] = [];
  let current = "";
  let quoted = false;
  let angle = false;
  for (const c of field) {
    if (c === '"') quoted = !quoted;
    else if (!quoted && c === "<") angle = true;
    else if (!quoted && c === ">") angle = false;
    if (!quoted && !angle && (c === "," || c === ";")) {
      if (current.trim() !== "") out.push(current.trim());
      current = "";
    } else {
      current += c;
    }
  }
  if (current.trim() !== "") out.push(current.trim());
  return out;
}

/** Adds the addresses of `extra` to `current` without repeating one already there. */
export function mergeAddresses(current: string, extra: string): string {
  const kept = entries(current);
  const seen = new Set(kept.map(emailOf));
  for (const entry of entries(extra)) {
    const key = emailOf(entry);
    if (!seen.has(key)) {
      seen.add(key);
      kept.push(entry);
    }
  }
  return kept.join(", ");
}

/**
 * The trigger that `textBefore` (the text of the paragraph up to the cursor)
 * ends with, when it stands as a word of its own: at the start or after white
 * space. The longest match wins. Comparison ignores case, as the core does
 * when it checks triggers for duplicates.
 */
export function findTrigger(textBefore: string, triggers: readonly string[]): string | null {
  let best: string | null = null;
  const lower = textBefore.toLowerCase();
  for (const trigger of triggers) {
    if (trigger === "" || !lower.endsWith(trigger.toLowerCase())) continue;
    const before = textBefore.slice(0, textBefore.length - trigger.length);
    if (before !== "" && !/\s$/.test(before)) continue;
    if (best === null || trigger.length > best.length) best = trigger;
  }
  return best;
}

/** The items whose name, subject or trigger contains every word typed, quick text first when `quickFirst`. */
export function filterItems(items: readonly Template[], query: string): Template[] {
  const words = query.toLowerCase().split(/\s+/).filter((w) => w !== "");
  if (words.length === 0) return [...items];
  return items.filter((t) => {
    const hay = `${t.name} ${t.subject} ${t.trigger ?? ""}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', nbsp: " ", "#39": "'" };

/** A one-line plain-text preview of a sanitized body. */
export function preview(html: string, max = 80): string {
  const text = html
    .replace(/<(br|\/p|\/li|\/h[1-6]|\/tr)\b[^>]*>/gi, " ")
    .replace(/<[^>]*>/g, "")
    .replace(/&(#39|amp|lt|gt|quot|nbsp);/g, (_, name: string) => ENTITIES[name] ?? "")
    .replace(/\s+/g, " ")
    .trim();
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

/** Templates, then quick text, each by name, as the store lists them. */
export function ofKind(items: readonly Template[], kind: Template["kind"]): Template[] {
  return items.filter((t) => t.kind === kind);
}

/** The body for "Save as template": the draft's HTML without the signature run and without empty paragraphs at either end. */
export function bodyForTemplate(html: string): string {
  return html.replace(/^(?:<p><\/p>)+|(?:<p><\/p>)+$/g, "");
}
