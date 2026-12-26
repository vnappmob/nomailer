// Licence check for the npm dependencies of the UI and of the repository root
// (the Tauri CLI) (card p0-17).
//
// Reads ui/package-lock.json and package-lock.json, which record an SPDX `license` for every package,
// so it needs no network and no extra tool. Run through scripts/ci.sh.
//
// Policy, kept in step with deny.toml for the Rust side:
//  - an `A OR B` expression passes when at least one option is allowed;
//  - an `A AND B` expression passes when every part is allowed;
//  - a package with no licence field, or one that is not listed, fails;
//  - MPL-2.0 is not on the general list. The packages in MPL_BUILD_ONLY are
//    reviewed exceptions, accepted only while the lockfile marks them as
//    development-only, that is, outside the application's runtime dependencies.
//  - BSD-2-Clause is not on the general list either; BY_NAME holds the packages
//    accepted with it, each for a reason recorded in the decision log.
//
// Caveat: the lockfile's `dev` flag means "not needed at runtime of the package",
// not "absent from the built bundle" (svelte is a dev dependency and is bundled).
// The licences that may be bundled are all on the permissive list; the MPL-2.0
// exceptions are tools Vite runs at build time and never copies into ui/dist.

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ALLOWED = new Set([
  "Apache-2.0",
  "BSD-3-Clause",
  "ISC",
  "MIT",
  "0BSD",
]);

const MPL_BUILD_ONLY = /^lightningcss(-.+)?$/;

// `entities` decodes the HTML entities of Vue's templates while the page of an
// Office file is built (card ux-142, D120); it is not in the built page. Its
// licence is permissive and asks for its notice only.
const BY_NAME = new Map([["entities", "BSD-2-Clause"]]);

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const LOCKS = [
  ["ui", join(root, "ui", "package-lock.json")],
  ["root", join(root, "package-lock.json")],
];

function acceptable(expression) {
  const text = expression.replace(/[()]/g, " ");
  return text.split(/\s+OR\s+/).some((option) =>
    option.split(/\s+AND\s+/).every((id) => ALLOWED.has(id.trim())),
  );
}

const failures = [];
const seen = new Map();
let count = 0;

for (const [project, lockPath] of LOCKS) {
  const lock = JSON.parse(readFileSync(lockPath, "utf8"));
  for (const [path, pkg] of Object.entries(lock.packages ?? {})) {
    if (path === "") continue; // the project itself
    // A workspace package of ui/ (packages/*, D94) is listed twice: as a link
    // under node_modules, which records no licence, and by its own folder,
    // which does and is checked like any other package.
    if (pkg.link) continue;
    count += 1;
    const name = path.includes("node_modules/")
      ? path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length)
      : (pkg.name ?? path);
    const where = `${project}: ${name}@${pkg.version} (${pkg.dev ? "build-time" : "runtime"})`;
    const licence = pkg.license;
    if (typeof licence !== "string" || licence === "") {
      failures.push(`${where}: no licence recorded in package-lock.json`);
      continue;
    }
    seen.set(licence, (seen.get(licence) ?? 0) + 1);
    if (acceptable(licence)) continue;
    if (BY_NAME.get(name) === licence) continue;
    if (licence === "MPL-2.0" && MPL_BUILD_ONLY.test(name.replace(/^@[^/]+\//, "")) && pkg.dev) continue;
    failures.push(`${where}: licence "${licence}" is not on the allow-list`);
  }
}

if (failures.length > 0) {
  console.error("npm licence check failed:");
  for (const line of failures) console.error(`  ${line}`);
  console.error(
    "Review the licence for compatibility with Apache-2.0 distribution (AGENTS.md, dependencies)." +
      " To accept it, update ALLOWED, MPL_BUILD_ONLY or BY_NAME in scripts/check-npm-licences.mjs after a decision-log entry.",
  );
  process.exit(1);
}

const summary = [...seen.entries()].map(([id, n]) => `${id} x${n}`).join(", ");
console.log(`npm licences ok: ${count} packages (${summary})`);
