#!/usr/bin/env bash
# Layer 2 of card ux-104 (D100; "Rendering fidelity tests" in
# docs/02-architecture.md): compares the original HTML of each message in a
# private folder with the core's rendering, in WebKit, at three widths in
# light and dark, and writes a report with the worst differences first.
# Opt-in, never part of scripts/ci.sh. The folder holds real mail: it is read,
# never copied into the repository, and the output goes outside it.
#
# Usage: scripts/render-compare.sh <dir-of-eml> [out-dir]
#   out-dir defaults to ~/PILITI/nomailer-notes/ux-104/report and is refused
#   when it lies inside a checkout of the repository.
# Needs `npm --prefix ui ci` once and `npx --prefix ui playwright install webkit`
# once (a download of about 86 MB). No server and no port are used.
set -eu
cd "$(dirname "$0")/.."
in="${1:?usage: scripts/render-compare.sh <dir-of-eml> [out-dir]}"
out="${2:-$HOME/PILITI/nomailer-notes/ux-104/report}"
[ -d "$in" ] || { echo "not a directory: $in" >&2; exit 2; }
mkdir -p "$out"
in="$(cd "$in" && pwd -P)"
out="$(cd "$out" && pwd -P)"
top="$(git rev-parse --show-toplevel)"
common="$(cd "$(git rev-parse --git-common-dir)/.." && pwd -P)"
for repo in "$top" "$common"; do
  case "$out/" in
    "$repo"/*) echo "refusing an output folder inside the repository: the report holds real mail" >&2; exit 2 ;;
  esac
done
rm -rf "$out/shots"
NOMAILER_RENDER_DIR="$in" NOMAILER_RENDER_OUT="$out" \
  cargo test -q -p nomailer-core --test render_corpus -- --ignored --nocapture render_folder_dump 2>&1 \
  | grep -E '^(messages:|error)' || true
[ -f "$out/results.json" ] || { echo "the dump step failed" >&2; exit 1; }
exec node scripts/render-compare.mjs "$out"
