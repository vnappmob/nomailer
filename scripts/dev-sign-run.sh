#!/usr/bin/env bash
# Cargo runner for development runs (`tauri dev`, `cargo run`): signs the freshly
# built binary, then runs it.
#
# On macOS an unsigned debug binary has a new signature after every rebuild, so
# the Keychain asks again whether it may read the account password. With
# NOMAILER_SIGN_IDENTITY set to a code-signing identity (a name or SHA-1 hash from
# `security find-identity -v -p codesigning`) every build carries the same
# designated requirement, so an "Always Allow" survives rebuilds. With the
# variable unset, or on another system, this script only runs the binary.
#
# Enable it in a local, untracked Cargo configuration (for example
# ~/.cargo/config.toml, or .cargo/config.toml in a checkout, which is not committed):
#
#   [target.aarch64-apple-darwin]
#   runner = "/absolute/path/to/nomailer/scripts/dev-sign-run.sh"
#
# or per shell, without a file (use x86_64 in the name on an Intel Mac):
#
#   export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/absolute/path/to/nomailer/scripts/dev-sign-run.sh
#
# The runner also applies to `cargo test`, where signing is harmless.
#
# Plain bash, compatible with the bash 3.2 that ships with macOS.
set -eu

# Keep in step with "identifier" in apps/desktop/tauri.conf.json.
IDENTIFIER=com.vnappmob.nomailer

if [ $# -lt 1 ]; then
  echo "usage: dev-sign-run.sh <binary> [args...]" >&2
  exit 2
fi

if [ "$(uname -s)" = "Darwin" ] && [ -n "${NOMAILER_SIGN_IDENTITY:-}" ]; then
  # A failed signature must not stop the run: the app still works, only the
  # Keychain asks again.
  codesign --force --sign "$NOMAILER_SIGN_IDENTITY" --identifier "$IDENTIFIER" "$1" 2>&1 \
    || echo "dev-sign-run: could not sign $1; running it unsigned" >&2
fi

exec "$@"
