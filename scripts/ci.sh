#!/usr/bin/env bash
# Local CI. Run from anywhere; it changes to the repository root.
#
#   scripts/ci.sh            all checks, including the desktop shell build on macOS
#   scripts/ci.sh --fast     skip the desktop shell build
#   scripts/ci.sh --verbose  stream each step's output instead of logging it
#
# Run it before every commit (D18). .github/workflows/ci.yml mirrors it on
# GitHub once the repository is published (D54), and adds the Linux and Windows
# builds; when you change a step here, change the matching workflow step too.
#
# Plain bash, compatible with the bash 3.2 that ships with macOS.
set -u

cd "$(dirname "$0")/.." || exit 1

FAST=0
VERBOSE=0
for arg in "$@"; do
  case "$arg" in
    --fast) FAST=1 ;;
    --verbose | -v) VERBOSE=1 ;;
    -h | --help)
      sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "error: unknown option: $arg (try --help)" >&2
      exit 2
      ;;
  esac
done

LOG_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nomailer-ci.XXXXXX")"
SUMMARY=""
START=$SECONDS

# run_step <name> <command> [args...]
# Runs the command, logs its output, stops the whole script on the first failure.
run_step() {
  local name="$1"
  shift
  local log="$LOG_DIR/$(printf '%s' "$name" | tr -c 'A-Za-z0-9' '_').log"
  local t0=$SECONDS
  printf '==> %s\n' "$name"
  local status=0
  if [ "$VERBOSE" -eq 1 ]; then
    "$@" 2>&1 | tee "$log"
    status=${PIPESTATUS[0]}
  else
    "$@" >"$log" 2>&1 || status=$?
  fi
  local elapsed=$((SECONDS - t0))
  if [ "$status" -ne 0 ]; then
    if [ "$VERBOSE" -eq 0 ]; then
      echo "---- last 40 lines of the log ----" >&2
      tail -n 40 "$log" >&2
      echo "----------------------------------" >&2
    fi
    SUMMARY="$SUMMARY$(printf '  FAIL  %-58s %4ss\n' "$name" "$elapsed")
"
    finish 1 "failed: $name (exit $status). Full log: $log"
  fi
  SUMMARY="$SUMMARY$(printf '  ok    %-58s %4ss\n' "$name" "$elapsed")
"
}

skip_step() {
  printf '==> %s (skipped: %s)\n' "$1" "$2"
  SUMMARY="$SUMMARY$(printf '  skip  %-58s  %s\n' "$1" "$2")
"
}

finish() {
  local code="$1" message="$2"
  printf '\nSummary\n%s\n' "$SUMMARY"
  printf 'Total: %ss\n' $((SECONDS - START))
  if [ "$code" -eq 0 ]; then
    printf '%s\n' "$message"
    rm -rf "$LOG_DIR"
  else
    printf 'error: %s\n' "$message" >&2
  fi
  exit "$code"
}

# ---- checks implemented in shell -------------------------------------------

check_toolchain() {
  command -v cargo >/dev/null || { echo "cargo not found: install Rust with rustup" >&2; return 1; }
  command -v npm >/dev/null || { echo "npm not found: install Node.js" >&2; return 1; }
  command -v rustup >/dev/null || { echo "rustup not found: it is needed to check the wasm32 target" >&2; return 1; }
  if ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then
    echo "missing target: run 'rustup target add wasm32-unknown-unknown'" >&2
    return 1
  fi
  cargo --version
  rustc --version
  node --version
  npm --version
}

# Invariant 4: the UI reaches Tauri only through ui/src/bridge.
check_tauri_imports() {
  local hits
  hits="$(grep -rn --include='*.ts' --include='*.svelte' '@tauri-apps' ui/src | grep -v '^ui/src/bridge/' || true)"
  if [ -n "$hits" ]; then
    printf '%s\n' "$hits"
    echo "error: Tauri API referenced outside ui/src/bridge (invariant 4)" >&2
    return 1
  fi
}

# D94: the editor package (ui/packages/editor) imports nothing from the
# application: not ui/src (by a relative path of two or more levels up that
# ends in src/, or by the name ui/src), not the bridge ($shell), not Tauri.
check_editor_boundary() {
  local hits
  hits="$(grep -rnE --include='*.ts' --include='*.svelte' --include='*.mjs' --include='*.js' \
    "ui/src|[\"'](\.\./){2,}src/|[\"']\\\$shell|@tauri-apps/" ui/packages/editor --exclude-dir=node_modules || true)"
  if [ -n "$hits" ]; then
    printf '%s\n' "$hits"
    echo "error: ui/packages/editor reaches the application (ui/src, the bridge or Tauri; D94)" >&2
    return 1
  fi
}

# Invariant 3: the core pulls in no async runtime, no randomness source and no
# OS event loop. Everything of that kind is reached through a shell trait.
check_core_dependencies() {
  local deps hits
  deps="$(cargo tree -p nomailer-core -e normal --prefix none)" || return 1
  hits="$(printf '%s\n' "$deps" | grep -E '^(tokio|async-std|smol|mio|rand|rand_core|getrandom|fastrand|uuid) ' || true)"
  if [ -n "$hits" ]; then
    printf '%s\n' "$hits"
    echo "error: nomailer-core depends on a runtime or randomness crate (invariant 3)" >&2
    return 1
  fi
}

# Licence policy for Rust dependencies is deny.toml; cargo-deny is a developer tool,
# not a project dependency (see AGENTS.md for the install command).
check_rust_licences() {
  if ! cargo deny --version >/dev/null 2>&1; then
    echo "missing tool: run 'cargo install cargo-deny --version 0.21.0 --locked'" >&2
    return 1
  fi
  cargo deny --version
  cargo deny --locked check licenses
}

# Known vulnerabilities (card sec-01). The RustSec database and the npm registry
# are read over the network, so an offline run fails here with a clear message
# instead of hanging. Policy: [advisories] in deny.toml (Rust; unmaintained and
# yanked crates fail too unless listed there with a reason) and, for npm,
# anything of high severity or above in the packages that ship (--omit=dev).
# site/ is website-only and never shipped, so it is not checked here.
check_online() {
  if ! curl -fsS -o /dev/null --max-time 15 -I https://github.com 2>/dev/null; then
    echo "error: no network. The advisory checks read the RustSec database and the npm registry; run them online." >&2
    return 1
  fi
}

check_rust_advisories() {
  check_online || return 1
  if ! cargo deny --version >/dev/null 2>&1; then
    echo "missing tool: run 'cargo install cargo-deny --version 0.21.0 --locked'" >&2
    return 1
  fi
  cargo deny --locked check advisories
}

check_npm_advisories() {
  check_online || return 1
  npm audit --omit=dev --audit-level=high || return 1
  npm --prefix ui audit --omit=dev --audit-level=high
}

# ---- steps -----------------------------------------------------------------

run_step "toolchain" check_toolchain
# Workspace members only: `--all` would also check the vendored crates (D25),
# which keep their upstream formatting.
run_step "rustfmt" cargo fmt --check

run_step "Root: install dependencies (Tauri CLI)" npm ci
run_step "UI: install dependencies" npm --prefix ui ci
run_step "UI: typecheck" npm --prefix ui run check
run_step "UI: unit tests" npm --prefix ui test
run_step "UI: build" npm --prefix ui run build
# The UI with the stub bridge, for the shell UI checks in a real WKWebView
# (apps/desktop/tests/shell_ui.rs, run by "desktop shell: test").
run_step "UI: build with the stub bridge" npm --prefix ui run build:e2e
# The web build (vite --mode web) needs the wasm-bindgen package from
# scripts/build-web.sh, which needs wasm-bindgen-cli; CI type-checks the web
# bridge (above) and checks the crates for wasm32 (below) instead.
run_step "invariant 4: Tauri APIs only in ui/src/bridge" check_tauri_imports
run_step "D94: the editor package imports nothing from the application" check_editor_boundary

run_step "clippy: workspace, native" cargo clippy --workspace --all-targets -- -D warnings
run_step "clippy: portable crates, wasm32" cargo clippy -p nomailer-core -p nomailer-backend-jmap -p nomailer-backend-ics -p nomailer-backend-dav -p nomailer-store-mem -p nomailer-wasm --target wasm32-unknown-unknown -- -D warnings

run_step "build: portable crates, native" cargo build -p nomailer-core -p nomailer-backend-jmap -p nomailer-backend-ics -p nomailer-backend-dav -p nomailer-store-mem -p nomailer-wasm
run_step "check: portable crates, wasm32" cargo check -p nomailer-core -p nomailer-backend-jmap -p nomailer-backend-ics -p nomailer-backend-dav -p nomailer-store-mem -p nomailer-wasm --target wasm32-unknown-unknown
run_step "test: portable crates, native" cargo test -p nomailer-core -p nomailer-backend-jmap -p nomailer-backend-ics -p nomailer-backend-dav -p nomailer-store-mem -p nomailer-wasm
run_step "test: stores (SQLite, in-memory, shared conformance suite), native" cargo test -p nomailer-store-sqlite -p nomailer-store-tests
run_step "test: IMAP + SMTP adapter, native" cargo test -p nomailer-backend-imap
run_step "test: PST import, native" cargo test -p nomailer-import-pst
run_step "invariant 3: core dependencies" check_core_dependencies

if [ "$FAST" -eq 1 ]; then
  skip_step "desktop shell: build and test" "--fast"
elif [ "$(uname -s)" != "Darwin" ]; then
  skip_step "desktop shell: build and test" "not macOS"
else
  run_step "desktop shell: build (custom-protocol)" cargo build -p nomailer-desktop --features custom-protocol
  run_step "desktop shell: test" cargo test -p nomailer-desktop
fi

# Licences (card p0-17): policy in deny.toml (Rust) and scripts/check-npm-licences.mjs (npm).
run_step "licence check: Rust dependencies (cargo-deny)" check_rust_licences
run_step "licence check: npm dependencies" node scripts/check-npm-licences.mjs
# Card sec-01: known vulnerabilities (needs the network; also run with --fast).
run_step "advisory check: Rust dependencies (cargo-deny)" check_rust_advisories
run_step "advisory check: npm dependencies (root and ui, shipped packages)" check_npm_advisories
# Card p2-16: the notices file must be generatable (every package has a licence text).
run_step "third-party notices: generate" node scripts/third-party-notices.mjs --check

finish 0 "All checks passed."
