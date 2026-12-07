// Layer 2 of card ux-104 (D100): screenshots the original HTML part of each
// message and the core's rendered document side by side, in Playwright's
// WebKit, at three widths in light and dark, scores the pixel difference and
// writes report.html, worst first. Run through scripts/render-compare.sh,
// which first writes <out>/NNNN-original.html, NNNN-rendered.html and
// results.json (the invariants of layer 1) with the opt-in Rust test.
//
// The input holds real mail. Every request except data: and about: is
// aborted for both sides and JavaScript is off, so nothing loads, runs or
// phones home; the console gets counts, indexes and scores, never subjects,
// addresses or text. No new dependency: Playwright comes from ui/, and the
// PNG files are read and written here with node:zlib.
//
// Usage: node scripts/render-compare.mjs <out-dir>
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const { webkit } = createRequire(path.join(root, "ui", "package.json"))("@playwright/test");

const out = path.resolve(process.argv[2] ?? "");
if (!process.argv[2] || !fs.existsSync(path.join(out, "results.json"))) {
  console.error("usage: node scripts/render-compare.mjs <out-dir with results.json>");
  process.exit(2);
}
const WIDTHS = [420, 640, 900];
const SCHEMES = ["light", "dark"];
const MAX_HEIGHT = 4000; // rows compared and shown; the rest of a long mail is cut off
const results = JSON.parse(fs.readFileSync(path.join(out, "results.json"), "utf8"));
fs.mkdirSync(path.join(out, "shots"), { recursive: true });

// ---- PNG: decode (8-bit, not interlaced) and re-encode ----
function decodePng(buf) {
  let pos = 8, width = 0, height = 0, type = 0;
  const idat = [];
  while (pos < buf.length) {
    const len = buf.readUInt32BE(pos);
    const kind = buf.toString("latin1", pos + 4, pos + 8);
    const data = buf.subarray(pos + 8, pos + 8 + len);
    if (kind === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      if (data[8] !== 8 || data[12] !== 0) throw new Error("unsupported PNG");
      type = data[9];
    } else if (kind === "IDAT") idat.push(data);
    pos += 12 + len;
  }
  const channels = { 0: 1, 2: 3, 4: 2, 6: 4 }[type];
  if (!channels) throw new Error("unsupported PNG colour type");
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = width * channels;
  const rgba = Buffer.alloc(width * height * 4, 255);
  let prev = Buffer.alloc(stride);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const line = Buffer.from(raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1)));
    for (let i = 0; i < stride; i++) {
      const a = i >= channels ? line[i - channels] : 0;
      const b = prev[i];
      const c = i >= channels ? prev[i - channels] : 0;
      let add = 0;
      if (filter === 1) add = a;
      else if (filter === 2) add = b;
      else if (filter === 3) add = (a + b) >> 1;
      else if (filter === 4) {
        const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        add = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      line[i] = (line[i] + add) & 255;
    }
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * 4, s = x * channels;
      if (channels >= 3) {
        rgba[o] = line[s]; rgba[o + 1] = line[s + 1]; rgba[o + 2] = line[s + 2];
        if (channels === 4) rgba[o + 3] = line[s + 3];
      } else {
        rgba[o] = rgba[o + 1] = rgba[o + 2] = line[s];
        if (channels === 2) rgba[o + 3] = line[s + 1];
      }
    }
    prev = line;
  }
  return { width, height, rgba };
}

function encodePng({ width, height, rgba }, rows) {
  const h = Math.min(height, rows);
  const raw = Buffer.alloc(h * (width * 4 + 1));
  for (let y = 0; y < h; y++) {
    raw[y * (width * 4 + 1)] = 0;
    rgba.copy(raw, y * (width * 4 + 1) + 1, y * width * 4, (y + 1) * width * 4);
  }
  const chunk = (kind, data) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(data.length, 0);
    head.write(kind, 4, "latin1");
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(zlib.crc32(Buffer.concat([head.subarray(4), data])) >>> 0, 0);
    return Buffer.concat([head, data, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** Share of the pixels of the union rectangle that differ clearly (the summed
 * channel difference above 60); a pixel outside one image counts as white. */
function difference(a, b) {
  const w = Math.max(a.width, b.width);
  const h = Math.min(MAX_HEIGHT, Math.max(a.height, b.height));
  const px = (img, x, y) => {
    if (x >= img.width || y >= img.height) return [255, 255, 255];
    const o = (y * img.width + x) * 4;
    return [img.rgba[o], img.rgba[o + 1], img.rgba[o + 2]];
  };
  let bad = 0;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const p = px(a, x, y), q = px(b, x, y);
      if (Math.abs(p[0] - q[0]) + Math.abs(p[1] - q[1]) + Math.abs(p[2] - q[2]) > 60) bad++;
    }
  }
  return { score: bad / (w * h), heightA: a.height, heightB: b.height };
}

// ---- pictures treated alike ----
// With images blocked the original shows broken-image boxes and NoMailer empty
// ones, so the score would measure missing pictures. Instead the core is
// rendered with images allowed and, in BOTH documents, every picture (remote,
// cid: or data:) becomes the same grey placeholder, keeping width and height
// attributes so sizes match. Network stays blocked as a guard.
const PLACEHOLDER = "data:image/svg+xml,%3Csvg%20xmlns%3D%27http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%27%20width%3D%2760%27%20height%3D%2740%27%20viewBox%3D%270%200%2060%2040%27%20preserveAspectRatio%3D%27none%27%3E%3Crect%20width%3D%2760%27%20height%3D%2740%27%20fill%3D%27%23cccccc%27%2F%3E%3C%2Fsvg%3E";
const PICTURE = /^\s*(?:https?:|\/\/|cid:|data:image)/i;
function neutralise(html) {
  const attr = (tag, name) =>
    tag.replace(new RegExp(`(\\s${name}\\s*=\\s*)(?:"([^"]*)"|'([^']*)'|([^\\s>]+))`, "gi"), (m, pre, a, b, c) =>
      PICTURE.test(a ?? b ?? c ?? "") ? `${pre}"${PLACEHOLDER}"` : m);
  return html
    .replace(/<img\b[^>]*>/gi, (tag) => attr(tag, "src").replace(/\ssrcset\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)/gi, ""))
    .replace(/<(table|td|th|tr|body|v:fill)\b[^>]*>/gi, (tag) => attr(tag, "background"))
    .replace(/url\(\s*(["']?)\s*(?:https?:|\/\/|cid:|data:image)[^)]*\)/gi, `url("${PLACEHOLDER}")`);
}

// ---- screenshots ----
const browser = await webkit.launch();
const htmlResults = results.filter((r) => r.html);
const failedIndexes = new Set();
for (const scheme of SCHEMES) {
  const context = await browser.newContext({
    colorScheme: scheme,
    javaScriptEnabled: false,
    viewport: { width: 900, height: 800 },
  });
  // Nothing is fetched for either side: the folder holds real mail.
  await context.route("**/*", (route) => {
    const url = route.request().url();
    return url.startsWith("data:") || url.startsWith("about:") ? route.continue() : route.abort();
  });
  for (const r of htmlResults) {
    const sides = {
      orig: await context.newPage(),
      core: await context.newPage(),
    };
    try {
      await sides.orig.setContent(neutralise(fs.readFileSync(path.join(out, `${r.index}-original.html`), "utf8")), { timeout: 15000 });
      await sides.core.setContent(neutralise(fs.readFileSync(path.join(out, `${r.index}-rendered.html`), "utf8")), { timeout: 15000 });
      r.shots ??= {};
      for (const width of WIDTHS) {
        const shot = {};
        const decoded = {};
        for (const [side, page] of Object.entries(sides)) {
          await page.setViewportSize({ width, height: 800 });
          // A page too large to snapshot whole (a very long unbreakable line) is
          // captured as the viewport only.
          const buf = await page.screenshot({ fullPage: true }).catch(() => page.screenshot());
          decoded[side] = decodePng(buf);
          const name = `shots/${r.index}-${scheme}-${width}-${side}.png`;
          fs.writeFileSync(path.join(out, name), encodePng(decoded[side], MAX_HEIGHT));
          shot[side] = name;
        }
        Object.assign(shot, difference(decoded.orig, decoded.core));
        r.shots[`${scheme}-${width}`] = shot;
      }
    } catch (e) {
      failedIndexes.add(r.index);
      r.error = String(e?.message ?? e).split("\n")[0].slice(0, 120);
    } finally {
      await sides.orig.close();
      await sides.core.close();
    }
  }
  await context.close();
}
await browser.close();

// ---- report ----
const worst = (r) => Math.max(0, ...Object.values(r.shots ?? {}).map((s) => s.score));
htmlResults.sort((a, b) => worst(b) - worst(a));
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const pct = (x) => `${(x * 100).toFixed(1)}%`;
const rows = htmlResults.map((r, rank) => {
  const keys = Object.keys(r.shots ?? {});
  const bad = r.failures.length
    ? `<p class="bad">Invariants: ${r.failures.map((f) => esc(`${f.id}: ${f.what}`)).join("; ")}${r.newWords.length ? ` (new words: ${esc(r.newWords.slice(0, 12).join(", "))})` : ""}</p>`
    : `<p class="ok">Invariants hold. ${pct(r.kept)} of ${r.words} visible words kept.</p>`;
  const pairs = keys.map((k) => {
    const s = r.shots[k];
    return `<h4>${esc(k)}: difference ${pct(s.score)} (heights ${s.heightA} and ${s.heightB})</h4>
<div class="pair"><figure><figcaption>Original</figcaption><img loading="lazy" src="${s.orig}"></figure><figure><figcaption>NoMailer</figcaption><img loading="lazy" src="${s.core}"></figure></div>`;
  }).join("");
  return `<details${rank < 3 ? " open" : ""}><summary><b>${rank + 1}.</b> ${esc(r.file)} (#${r.index}) worst difference ${pct(worst(r))}${r.failures.length ? ' <span class="bad">invariants broken</span>' : ""}${r.error ? ` <span class="bad">not captured: ${esc(r.error)}</span>` : ""}</summary>${bad}${pairs}</details>`;
}).join("\n");
const textOnly = results.filter((r) => !r.html).length;
fs.writeFileSync(path.join(out, "report.html"), `<!doctype html><html><head><meta charset="utf-8"><title>Rendering comparison</title>
<style>body{font:14px system-ui;margin:20px;background:#fafafa;color:#222}.pair{display:flex;gap:12px;align-items:flex-start}figure{margin:0;flex:1;min-width:0;overflow:auto;border:1px solid #ccc;background:#fff}figcaption{font-weight:600;padding:4px 8px;background:#eee}img{max-width:100%}.bad{color:#b00020}.ok{color:#2e7d32}details{margin:8px 0;padding:8px;border:1px solid #ddd;background:#fff}summary{cursor:pointer}</style></head><body>
<h1>Rendering comparison</h1><p>${results.length} messages, ${htmlResults.length} with HTML (${textOnly} without), ${htmlResults.length - failedIndexes.size} captured, ${failedIndexes.size} not captured. Both sides without network or scripts; every picture is the same grey placeholder on both sides (the core is rendered with images allowed). Sorted by the worst pixel difference across widths ${WIDTHS.join(", ")} and light and dark.</p>
${rows}</body></html>`);
fs.writeFileSync(path.join(out, "results.json"), JSON.stringify(results, null, 2));

const scores = htmlResults.map(worst).sort((a, b) => b - a);
console.log(`captured ${htmlResults.length - failedIndexes.size} of ${htmlResults.length} messages with HTML (${failedIndexes.size} failed), ${textOnly} without HTML`);
console.log(`worst difference ${pct(scores[0] ?? 0)}, median ${pct(scores[Math.floor(scores.length / 2)] ?? 0)}`);
console.log(`worst five indexes: ${htmlResults.slice(0, 5).map((r) => `#${r.index} ${pct(worst(r))}`).join(", ")}`);
console.log(`messages with an invariant broken: ${results.filter((r) => r.failures.length).length}`);
console.log(`report: ${path.join(out, "report.html")}`);
