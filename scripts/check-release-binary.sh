#!/usr/bin/env bash
# Fails when a built app holds the control of the measuring build of the Office window (the Cargo
# feature `office-measure`, `apps/desktop/src/office/control.rs`), which opens any file and runs
# scripts on command. Never ship such a build. Run by .github/workflows/release.yml.
#
# Usage: scripts/check-release-binary.sh <directory of the built binary>
set -euo pipefail
dir=${1:?the directory of the built binary}
found=0
for binary in "$dir"/nomailer-desktop "$dir"/nomailer-desktop.exe; do
  [ -f "$binary" ] || continue
  found=1
  # A string every build holds: without it the search proves nothing.
  grep -aq -e '--office-reader' "$binary" || { echo "error: $binary cannot be searched" >&2; exit 1; }
  if grep -aq 'NOMAILER_OFFICE_CONTROL' "$binary"; then
    echo "error: $binary was built with the feature office-measure" >&2
    exit 1
  fi
done
[ "$found" = 1 ] || { echo "error: no binary in $dir" >&2; exit 1; }
echo "$dir: no measuring build"
