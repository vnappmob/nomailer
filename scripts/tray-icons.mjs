#!/usr/bin/env node
// Draws the tray icon pictures in `apps/desktop/icons/tray/` (card ux-107,
// D102; architecture document, "Tray") from the shapes of the Design
// Reference: the macOS template glyph (the app's "n" in a rounded square,
// with the unread dot cut out of the frame) at 36 by 36 pixels for an
// 18-point icon, and the coloured app icon with a yellow badge (a number
// from 1 to 9, "9+" or a dot) at 32 by 32 pixels.
//
// Run by hand after `npm --prefix ui ci` and `npx --prefix ui playwright
// install webkit`; not part of CI. The pictures are committed.
//
//   node scripts/tray-icons.mjs

import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const { webkit } = createRequire(path.join(root, "ui", "package.json"))("@playwright/test");
const out = path.join(root, "apps", "desktop", "icons", "tray");

/** The macOS glyph on an 18 by 18 grid, black on transparent (a template image). */
function glyph(unread) {
  const mask = unread
    ? `<defs><mask id="m"><rect width="18" height="18" fill="#fff"/><circle cx="14.6" cy="3.4" r="4.3" fill="#000"/></mask></defs>`
    : "";
  const dot = unread ? `<circle cx="14.6" cy="3.4" r="2.7" fill="#000"/>` : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" width="36" height="36" viewBox="0 0 18 18">${mask}
    <g ${unread ? 'mask="url(#m)"' : ""} fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
      <rect x="1.75" y="1.75" width="14.5" height="14.5" rx="4"/>
      <path d="M6.2 12.6V7.4M6.2 9.6c0-1.4 1.1-2.3 2.5-2.3s2.6.9 2.6 2.5v2.8"/>
    </g>${dot}</svg>`;
}

/** The coloured app icon (`apps/desktop/icons/icon.svg`) with a badge: "", "•" or its text. */
function colour(badge) {
  const wide = badge.length > 1;
  // The badge and the gap around it, cut out of the tile so it reads on any taskbar.
  const shape = (grow) =>
    badge === "•"
      ? `<circle cx="25" cy="25" r="${6 + grow}"/>`
      : wide
        ? `<rect x="${11 - grow}" y="${14 - grow}" width="${21 + 2 * grow}" height="${18 + 2 * grow}" rx="${9 + grow}"/>`
        : `<circle cx="23" cy="23" r="${9 + grow}"/>`;
  const cut = badge
    ? `<mask id="m"><rect width="32" height="32" fill="#fff"/><g fill="#000">${shape(1.5)}</g></mask>`
    : "";
  const label =
    badge && badge !== "•"
      ? `<text x="${wide ? 21.5 : 23}" y="23" text-anchor="middle" dominant-baseline="central" font-family="-apple-system, 'Helvetica Neue', Arial, sans-serif" font-weight="700" font-size="${wide ? 13 : 14}" fill="#3d2f00">${badge === "9+" ? "9+" : badge}</text>`
      : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
    <defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2dd4bf"/><stop offset="1" stop-color="#0f766e"/></linearGradient>${cut}</defs>
    <g ${badge ? 'mask="url(#m)"' : ""}><svg width="32" height="32" viewBox="100 100 824 824">
      <rect x="100" y="100" width="824" height="824" rx="185" fill="url(#g)"/>
      <path d="M330 700V400M330 520C330 440 400 380 500 380S694 440 694 540V700" fill="none" stroke="#fff" stroke-width="96" stroke-linecap="round" stroke-linejoin="round"/>
      <circle cx="716" cy="330" r="52" fill="#fde68a"/>
    </svg></g>
    ${badge ? `<g fill="#fde68a">${shape(0)}</g>${label}` : ""}</svg>`;
}

const pictures = [
  ["macos.png", glyph(false), 36],
  ["macos-unread.png", glyph(true), 36],
  ["colour.png", colour(""), 32],
  ["colour-dot.png", colour("•"), 32],
  ["colour-9plus.png", colour("9+"), 32],
  ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => [`colour-${n}.png`, colour(String(n)), 32]),
];

fs.mkdirSync(out, { recursive: true });
const browser = await webkit.launch();
try {
  const page = await browser.newPage({ deviceScaleFactor: 1 });
  for (const [name, svg, size] of pictures) {
    await page.setViewportSize({ width: size, height: size });
    await page.setContent(`<!doctype html><html><body style="margin:0;background:transparent">${svg}</body></html>`);
    await page.locator("svg").first().screenshot({ path: path.join(out, name), omitBackground: true });
    console.log(name);
  }
} finally {
  await browser.close();
}
