#!/usr/bin/env bash
# Sets the app version everywhere it lives, then prints the release steps.
#
#   scripts/bump-version.sh 0.2.0
#
# Version sources, all set to the same value:
#   package.json (and package-lock.json)  apps/desktop/tauri.conf.json reads it
#   ui/package.json (and its lock file)
#   [workspace.package] version in Cargo.toml (and the workspace crates in Cargo.lock)
# .github/workflows/release.yml refuses a tag that differs from them.
# The procedure is in CONTRIBUTING.md, "Releasing". Plain bash 3.2.
set -euo pipefail

v=${1:?usage: $0 X.Y.Z}
[[ $v =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || { echo "error: not a semantic version: $v" >&2; exit 1; }
cd "$(dirname "$0")/.."

npm version "$v" --no-git-tag-version --allow-same-version >/dev/null
npm --prefix ui version "$v" --no-git-tag-version --allow-same-version >/dev/null
# The first `version = ...` line after [workspace.package]; perl behaves the
# same on macOS and Linux.
perl -0pi -e "s/(\[workspace\.package\]\nversion = )\"[^\"]*\"/\${1}\"$v\"/" Cargo.toml
grep -q "^version = \"$v\"\$" Cargo.toml || { echo "error: could not set the version in Cargo.toml" >&2; exit 1; }
# Refresh the workspace crates' versions in Cargo.lock without touching dependencies.
cargo metadata --offline --format-version 1 >/dev/null

echo "Version set to $v. Next (CONTRIBUTING.md, \"Releasing\"):"
echo "  1. Move the CHANGELOG.md \"Unreleased\" entries under \"## [$v] - $(date +%F)\""
echo "  2. scripts/ci.sh, then: git commit -s -am \"chore(release): v$v\" && git tag v$v"
echo "  3. git push && git push origin v$v"
echo "  4. gh release create v$v --draft --verify-tag --title \"NoMailer v$v\" --notes \"See CHANGELOG.md\""
echo "     (the workflow's token cannot create releases; it uploads into this draft)"
