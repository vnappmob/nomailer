/**
 * Calendar colours: the eight swatches of the colour picker and how any
 * `#rrggbb` is shown. A colour that is one of the eight uses the theme's
 * tokens (`--cal-1` … `--cal-8`, light and dark); any other colour gets a
 * fill and a text colour mixed from it, so a free choice stays readable in
 * both themes. Tested in `ui/tests/calendar.test.mjs`.
 */

/** The picker's swatches in order; the hex is the colour as stored on the server (the light theme's). */
export const SWATCHES: { token: number; hex: string; name: string }[] = [
  { token: 1, hex: "#0f766e", name: "Teal" },
  { token: 2, hex: "#4f5bd5", name: "Indigo" },
  { token: 3, hex: "#b45309", name: "Amber" },
  { token: 4, hex: "#be185d", name: "Rose" },
  { token: 5, hex: "#6d28d9", name: "Violet" },
  { token: 6, hex: "#0369a1", name: "Blue" },
  { token: 7, hex: "#4d7c0f", name: "Green" },
  { token: 8, hex: "#57534e", name: "Grey" },
];

/** Share of the calendar colour in the fill (the rest is the surface) and in the text (the rest is the text colour), in percent. */
export const FILL_PERCENT = 14;
export const TEXT_PERCENT = 30;

/** `#rrggbb` in lower case, or null when `value` is not one. */
export function normaliseHex(value: string | null | undefined): string | null {
  const v = (value ?? "").trim().toLowerCase();
  return /^#[0-9a-f]{6}$/.test(v) ? v : null;
}

/** The swatch token (1 to 8) a stored colour stands for, or null for a free colour. */
export function tokenOf(color: string | null | undefined): number | null {
  const hex = normaliseHex(color);
  return SWATCHES.find((s) => s.hex === hex)?.token ?? null;
}

/**
 * The custom properties an event, a swatch or a calendar checkbox reads:
 * `--c` (the bar), `--c-soft` (the fill) and `--c-text`. A calendar without
 * a colour takes `fallback`, one of the first four tokens chosen from its
 * position in the list (`colourIndex` in `dates.ts`).
 */
export function colourStyle(color: string | null | undefined, fallback: number): string {
  const token = tokenOf(color) ?? (normaliseHex(color) ? null : fallback);
  if (token !== null) {
    return `--c: var(--cal-${token}); --c-soft: var(--cal-${token}-soft); --c-text: var(--cal-${token}-text);`;
  }
  const hex = normaliseHex(color);
  return (
    `--c: ${hex}; ` +
    `--c-soft: color-mix(in srgb, ${hex} ${FILL_PERCENT}%, var(--surface)); ` +
    `--c-text: color-mix(in srgb, ${hex} ${TEXT_PERCENT}%, var(--text));`
  );
}

/** Relative luminance of `#rrggbb` (WCAG). */
export function luminance(hex: string): number {
  const channel = (i: number) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** WCAG contrast ratio of two `#rrggbb` colours. */
export function contrast(a: string, b: string): number {
  const [la, lb] = [luminance(a), luminance(b)];
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** `a` with `percent` of it mixed into `b`, as CSS `color-mix(in srgb, a percent, b)` computes it. */
export function mix(a: string, percent: number, b: string): string {
  const out = [1, 3, 5].map((i) => {
    const x = parseInt(a.slice(i, i + 2), 16);
    const y = parseInt(b.slice(i, i + 2), 16);
    return Math.round((x * percent + y * (100 - percent)) / 100);
  });
  return `#${out.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}
