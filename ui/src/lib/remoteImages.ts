// What the notice above a message body says about its remote images, and
// which choices it offers (card ux-45, D52). Pure, so it is unit tested.
import type { Message } from "../bridge";

/** What the reader may choose: this message, its sender, its domain. */
export type ImageChoice = "message" | "sender" | "domain";

export type ImageNotice =
  | { kind: "none" }
  | { kind: "blocked"; text: string; choices: { choice: ImageChoice | "settings"; label: string }[] }
  | { kind: "junk"; text: string }
  | { kind: "partial"; text: string };

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/**
 * The notice for `m`. `failed` counts images the frame could not load
 * after they were allowed; `canChoose` and `canOpenSettings` say whether the
 * view can act on a choice.
 */
export function imageNotice(m: Message, failed: number, canChoose: boolean, canOpenSettings: boolean): ImageNotice {
  const state = m.images ?? (m.blockedRemote > 0 ? "blocked" : "allowed");
  if (state === "junk") {
    return m.blockedRemote > 0
      ? { kind: "junk", text: "Pictures from the internet are never loaded in Junk Email, to protect your privacy." }
      : { kind: "none" };
  }
  if (state === "allowed") {
    const missing = failed + m.blockedRemote;
    if (missing === 0) return { kind: "none" };
    return {
      kind: "partial",
      text:
        failed > 0
          ? `${plural(failed, "picture", "pictures")} could not be loaded securely.`
          : "Some styles of this message are not loaded, to protect your privacy.",
    };
  }
  if (m.blockedRemote === 0) return { kind: "none" };
  const text = `nomailer blocked ${plural(m.blockedRemote, "remote image or style", "remote images or styles")} in this message to protect your privacy.`;
  const choices: { choice: ImageChoice | "settings"; label: string }[] = [];
  if (canChoose && m.remotePolicy !== "block") {
    choices.push({ choice: "message", label: "Show images" });
    const sender = m.from[0]?.email;
    if (m.trust !== false && sender) {
      choices.push({ choice: "sender", label: `Always from ${sender}` });
      if (m.trustDomain) choices.push({ choice: "domain", label: `Always from @${m.trustDomain}` });
    }
  }
  if (canOpenSettings && m.trust !== false) choices.push({ choice: "settings", label: "Privacy settings…" });
  return { kind: "blocked", text, choices };
}

/** The trackers line under the notice (card ux-60, D64). */
export interface TrackerLine {
  text: string;
  hosts: string[];
  /** Hosts beyond the listed ones, for "and n more". */
  more: number;
}

/**
 * The trackers line for `m`, or `null` when none were removed. The same in
 * every image state: trackers stay blocked after Show images.
 */
export function trackerLine(m: Message): TrackerLine | null {
  const count = m.trackersBlocked ?? 0;
  if (count <= 0) return null;
  const hosts = m.trackerHosts ?? [];
  const total = Math.max(m.trackerHostTotal ?? hosts.length, hosts.length);
  return { text: `${plural(count, "tracker", "trackers")} blocked`, hosts, more: total - hosts.length };
}

/** Images of a frame's document that finished without loading. */
export function failedImages(doc: Document | null): number {
  if (!doc) return 0;
  let n = 0;
  for (const img of Array.from(doc.images)) {
    const src = img.getAttribute("src") ?? "";
    if (src.startsWith("https:") && img.complete && img.naturalWidth === 0) n += 1;
  }
  return n;
}

/**
 * Svelte action for a message frame: reports the images that failed once
 * the document has loaded (its `load` waits for its images).
 */
export function watchImages(frame: HTMLIFrameElement, report: (failed: number) => void) {
  let current = report;
  const loaded = () => current(failedImages(frame.contentDocument));
  frame.addEventListener("load", loaded);
  return {
    update(next: (failed: number) => void) {
      current = next;
    },
    destroy() {
      frame.removeEventListener("load", loaded);
    },
  };
}
