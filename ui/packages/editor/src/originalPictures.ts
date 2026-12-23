/**
 * Remote pictures of the original of a reply or forward (card ux-134, D115).
 * The body holds such a picture as an `img` without a `src`, its address in
 * `data-original-src`: a browser starts loading an `img` with a `src` as soon
 * as the element is created, also in a copy that is never shown. The core
 * turns the attribute into `src` when the message is built.
 */

/** The attribute; the core's `ORIGINAL_SRC`. */
export const ORIGINAL_SRC = "data-original-src";

/** The address when it is an `https:` address with a host, else null; the core checks it again on every save. */
export function originalAddress(value: string | null): string | null {
  if (value === null || !/^https:\/\//i.test(value)) return null;
  try {
    return new URL(value).hostname === "" ? null : value;
  } catch {
    return null;
  }
}

/** Which addresses pasted content may bring: those this editor holds or held. */
export class KnownPictures {
  private readonly seen = new Set<string>();

  add(address: unknown): void {
    if (typeof address === "string") this.seen.add(address);
  }

  has(address: string | null): boolean {
    return address !== null && this.seen.has(address);
  }
}
