// Generates THIRD-PARTY-NOTICES for the desktop app (card p2-16, D19, D25).
//
//   node scripts/third-party-notices.mjs [output-file]
//   node scripts/third-party-notices.mjs --check      generate to a temporary file, then discard it
//
// Default output: <cargo target dir>/third-party-notices/THIRD-PARTY-NOTICES.txt.
// The file is generated, never committed; scripts/build-bundle.sh and
// scripts/run-desktop.sh put it in the app bundle (Contents/Resources).
//
// Rust: the packages reachable from nomailer-desktop through normal (not build
// or dev) dependencies in `cargo metadata`, for every platform in Cargo.lock, so
// one file serves every shell. Build-only crates are left out. Path dependencies
// outside the workspace (vendor/, D25) are included like registry crates.
// npm: ui/package-lock.json, run-time packages plus the build-time packages
// that Vite copies into the bundle (BUNDLED_DEV_ROOTS and their dependencies).
// Needs `npm ci` first, because licence files are read from ui/node_modules.
//
// The script fails when a package has no licence file, so a missing notice
// cannot ship unnoticed. It needs no tool beyond Node.js and Cargo.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DESKTOP = "nomailer-desktop";

// Build-time npm packages whose code ends up in ui/dist. svelte is a
// devDependency, but its runtime is bundled into the app.
const BUNDLED_DEV_ROOTS = ["svelte"];

// MPL-2.0 packages accepted by D19. They are unmodified registry copies; the
// notices name where the covered source can be obtained.
const MPL_CRATES = new Set(["cssparser", "cssparser-macros", "dtoa-short", "option-ext", "selectors"]);

// Preference order when a package carries no licence file: the standard text of
// the first of its licence options that has a template in scripts/licence-texts/.
const FALLBACK_ORDER = ["MIT", "Apache-2.0", "BSD-3-Clause", "MPL-2.0"];
const TEMPLATE_DIR = join(ROOT, "scripts", "licence-texts");

const LICENCE_FILE = /^(licen[cs]e|copying|unlicen[cs]e|notice|copyright)([-_. ].*)?$/i;

const args = process.argv.slice(2);
const check = args.includes("--check");
const outArg = args.find((a) => !a.startsWith("--"));

function cargoMetadata() {
  const out = execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
    cwd: ROOT,
    maxBuffer: 1 << 28,
    encoding: "utf8",
  });
  return JSON.parse(out);
}

function licenceFiles(dir) {
  if (!existsSync(dir)) return [];
  const found = [];
  const walk = (d, depth) => {
    for (const entry of readdirSync(d, { withFileTypes: true })) {
      // Some packages ship their licence files as symlinks, so follow them.
      let info;
      try {
        info = statSync(join(d, entry.name));
      } catch {
        continue; // dangling link
      }
      if (info.isFile() && LICENCE_FILE.test(entry.name)) found.push(join(d, entry.name));
      // Some packages keep licence files one level down (LICENSES/, licenses/).
      else if (info.isDirectory() && depth === 0 && /^licen[cs]es?$/i.test(entry.name)) walk(join(d, entry.name), 1);
      else if (info.isFile() && depth === 1) found.push(join(d, entry.name));
    }
  };
  walk(dir, 0);
  return found.sort();
}

function readTexts(dir) {
  return licenceFiles(dir).map((f) => readFileSync(f, "utf8").replace(/\r\n/g, "\n").trim());
}

// Fonts compiled into a crate have licences of their own, which ask to be shipped with them: the
// texts beside the fonts in the crate (amba-office: fonts/Carlito-OFL.txt and others, card ux-142).
// The build leaves out the fonts of its feature `fallback-fonts` (apps/desktop/Cargo.toml).
const FONT_CRATES = new Set(["amba-office"]);
const FONTS_LEFT_OUT = /^(NotoSans|FiraMono)-/;
function fontTexts(name, dir) {
  if (!FONT_CRATES.has(name)) return [];
  const fonts = join(dir, "fonts");
  const texts = readdirSync(fonts).sort().filter((n) => /-(OFL|Apache-2\.0)\.txt$/.test(n) && !FONTS_LEFT_OUT.test(n));
  if (texts.length === 0) throw new Error(`${fonts}: no licence text for the bundled fonts`);
  return texts.map((n) => `Bundled fonts (${n.replace(/\.txt$/, "")})\n\n${readFileSync(join(fonts, n), "utf8").replace(/\r\n/g, "\n").trim()}`);
}

// Standard text for a package that ships no licence file. The copyright line
// names no holder; the package list names the authors from the package manifest.
function fallbackText(expression) {
  const options = expression.replace(/[()]/g, " ").split(/\s+OR\s+|\//).map((o) => o.trim());
  for (const id of FALLBACK_ORDER) {
    const file = join(TEMPLATE_DIR, `${id}.txt`);
    if (options.includes(id) && existsSync(file)) {
      return readFileSync(file, "utf8").replace("{{holders}}", "the holders named for each package above").trim();
    }
  }
  return null;
}

function authorList(value) {
  const one = (a) => (typeof a === "string" ? a : (a?.name ?? ""));
  const list = Array.isArray(value) ? value.map(one) : [one(value)];
  // Drop e-mail addresses: the notice names holders, and addresses are personal data.
  return list.map((a) => a.replace(/\s*[<(][^>)]*[>)]/g, "").trim()).filter(Boolean).join(", ");
}

function rustPackages() {
  const meta = cargoMetadata();
  const byId = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const root = meta.packages.find((p) => p.name === DESKTOP);
  if (!root) throw new Error(`${DESKTOP} not found in cargo metadata`);
  const workspace = new Set(meta.workspace_members);
  const seen = new Set();
  const stack = [root.id];
  while (stack.length > 0) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const dep of nodes.get(id)?.deps ?? []) {
      // dep_kinds with kind null are normal dependencies; "build" and "dev" are not shipped.
      if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
    }
  }
  const result = [];
  for (const id of seen) {
    if (workspace.has(id)) continue; // the project's own crates are Apache-2.0 (LICENSE)
    const p = byId.get(id);
    const dir = dirname(p.manifest_path);
    result.push({
      ecosystem: "Rust",
      name: p.name,
      version: p.version,
      licence: p.license ?? "",
      homepage: p.repository ?? p.homepage ?? "",
      vendored: p.source === null,
      authors: authorList(p.authors),
      texts: [...readTexts(dir), ...fontTexts(p.name, dir)],
    });
  }
  return result;
}

function npmPackages() {
  const lock = JSON.parse(readFileSync(join(ROOT, "ui", "package-lock.json"), "utf8"));
  const packages = lock.packages ?? {};
  // Name -> lockfile entry key, for the nearest hoisted location only; the
  // lockfile of this project has no nested duplicates with different licences.
  const keyOf = (name) => `node_modules/${name}`;
  const wanted = new Set();
  const addTree = (name) => {
    const key = keyOf(name);
    const pkg = packages[key];
    if (!pkg || wanted.has(key)) return;
    wanted.add(key);
    for (const dep of Object.keys(pkg.dependencies ?? {})) addTree(dep);
  };
  for (const [key, pkg] of Object.entries(packages)) {
    // Optional runtime packages are native Node.js add-ons (PDF.js's canvas
    // for Node, card p4-22): npm installs only the one for the machine, and
    // the browser bundle never contains them.
    if (key === "" || pkg.dev || pkg.optional) continue;
    // The workspace packages of ui/ (packages/*, D94) are this project's own
    // code, not third-party software.
    if (pkg.link || !key.includes("node_modules/")) continue;
    wanted.add(key);
  }
  for (const root of BUNDLED_DEV_ROOTS) addTree(root);
  const result = [];
  for (const key of [...wanted].sort()) {
    const pkg = packages[key];
    const name = key.slice(key.lastIndexOf("node_modules/") + "node_modules/".length);
    const dir = join(ROOT, "ui", key);
    if (!existsSync(dir)) {
      throw new Error(`ui/${key} is missing: run 'npm --prefix ui ci' first`);
    }
    let homepage = "";
    let authorSource = [];
    try {
      const manifest = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
      const repo = manifest.repository;
      authorSource = manifest.author ?? manifest.authors ?? [];
      homepage = (typeof repo === "string" ? repo : repo?.url) ?? manifest.homepage ?? "";
    } catch {
      // The package has no readable manifest; the lockfile still gives name and version.
    }
    result.push({
      ecosystem: "npm",
      name,
      version: pkg.version,
      licence: typeof pkg.license === "string" ? pkg.license : "",
      homepage: homepage.replace(/^git\+/, ""),
      vendored: false,
      authors: authorList(authorSource),
      texts: readTexts(dir),
    });
  }
  return result;
}

function build() {
  const all = [...rustPackages(), ...npmPackages()];
  const problems = [];
  for (const p of all) {
    if (p.licence === "") problems.push(`${p.ecosystem} ${p.name} ${p.version}: no licence in its manifest`);
    if (p.texts.length === 0 && p.licence !== "") {
      const text = fallbackText(p.licence);
      if (text === null) problems.push(`${p.ecosystem} ${p.name} ${p.version} (${p.licence}): no licence file and no standard text for it`);
      else {
        p.texts = [text];
        p.fromTemplate = true;
      }
    }
  }
  if (problems.length > 0) {
    console.error("third-party notices cannot be generated:");
    for (const line of problems) console.error(`  ${line}`);
    console.error("Add a standard text to scripts/licence-texts/ and FALLBACK_ORDER after review.");
    process.exit(1);
  }

  // Group packages that share the same set of licence texts, so each text
  // appears once with the list of packages it covers.
  const groups = new Map();
  for (const p of all) {
    const key = JSON.stringify(p.texts);
    if (!groups.has(key)) groups.set(key, { texts: p.texts, packages: [] });
    groups.get(key).packages.push(p);
  }
  const ordered = [...groups.values()]
    .map((g) => ({ ...g, packages: g.packages.sort((a, b) => (a.name + a.version).localeCompare(b.name + b.version)) }))
    .sort((a, b) => b.packages.length - a.packages.length || a.packages[0].name.localeCompare(b.packages[0].name));

  const rule = "=".repeat(78);
  const lines = [];
  lines.push("THIRD-PARTY NOTICES", "", "NoMailer is licensed under the Apache License 2.0. It includes the third-party");
  lines.push("software listed below. Each licence text follows the packages it applies to.", "");
  const mpl = all.filter((p) => p.ecosystem === "Rust" && MPL_CRATES.has(p.name));
  if (mpl.length > 0) {
    lines.push("Mozilla Public License 2.0 components", "");
    lines.push("These crates are used unmodified, as published on crates.io, and are linked");
    lines.push("into the application. Their source code is available from the crates.io");
    lines.push("package of the same name and version, and from the repositories listed:", "");
    for (const p of mpl) lines.push(`  ${p.name} ${p.version}  ${p.homepage}`);
    lines.push("");
  }
  const vendored = all.filter((p) => p.vendored);
  if (vendored.length > 0) {
    lines.push("Patched copies", "");
    lines.push("These MIT-licensed crates are included from the vendor/ directory of the");
    lines.push("NoMailer source tree with the changes recorded in vendor/outlook-pst/VENDORED.md:", "");
    for (const p of vendored) lines.push(`  ${p.name} ${p.version}  ${p.homepage}`);
    lines.push("");
  }
  const rustCount = all.filter((p) => p.ecosystem === "Rust").length;
  lines.push(`Packages: ${rustCount} Rust crates, ${all.length - rustCount} npm packages.`, "");
  for (const g of ordered) {
    lines.push(rule, "");
    lines.push("Used by:", "");
    for (const p of g.packages) {
      const where = p.homepage ? `  ${p.homepage}` : "";
      const holders = p.fromTemplate ? `  [copyright: ${p.authors || "the package authors"}]` : "";
      lines.push(`  ${p.name} ${p.version} (${p.licence}${p.ecosystem === "npm" ? ", npm" : ""})${where}${holders}`);
    }
    lines.push("");
    g.texts.forEach((text, i) => {
      if (i > 0) lines.push("", "-".repeat(40), "");
      lines.push(text);
    });
    lines.push("");
  }
  return lines.join("\n");
}

const text = build();
let out;
if (check) {
  const dir = mkdtempSync(join(tmpdir(), "nomailer-notices."));
  out = join(dir, "THIRD-PARTY-NOTICES.txt");
  writeFileSync(out, text);
  const size = text.length;
  rmSync(dir, { recursive: true, force: true });
  console.log(`third-party notices ok: ${size} bytes`);
} else {
  if (outArg) out = resolve(outArg);
  else {
    const meta = JSON.parse(execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], { cwd: ROOT, encoding: "utf8", maxBuffer: 1 << 26 }));
    out = join(meta.target_directory, "third-party-notices", "THIRD-PARTY-NOTICES.txt");
  }
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(out, text);
  console.log(`wrote ${out} (${text.length} bytes)`);
}
