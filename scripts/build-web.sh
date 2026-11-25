#!/usr/bin/env bash
# Builds the core for the browser and generates its JavaScript glue in
# ui/wasm-pkg (not committed), for `npm --prefix ui run dev:web` and
# `build:web`. Debug build only (AGENTS.md, "Disk usage").
#
# Needs wasm-bindgen-cli at the exact version of the wasm-bindgen crate in
# Cargo.lock:  cargo install wasm-bindgen-cli --version <that version> --locked
set -euo pipefail

cd "$(dirname "$0")/.."

want="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)"
have="$(wasm-bindgen --version 2>/dev/null | awk '{ print $2 }' || true)"
if [ "$have" != "$want" ]; then
  echo "error: wasm-bindgen $want is needed (found: ${have:-none})." >&2
  echo "Install it with: cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

target_dir="$(cargo metadata --format-version 1 --no-deps | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).target_directory))')"

CARGO_INCREMENTAL=0 cargo build -p nomailer-wasm --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir ui/wasm-pkg --out-name nomailer_wasm \
  "$target_dir/wasm32-unknown-unknown/debug/nomailer_wasm.wasm"
ls -l ui/wasm-pkg/nomailer_wasm_bg.wasm
