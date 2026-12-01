#!/usr/bin/env bash
# Builds the UI and the desktop shell, optionally signs it, and runs it.
#
#   scripts/run-desktop.sh            build, sign if configured, run
#   scripts/run-desktop.sh --no-run   build and sign only
#
# On macOS an unsigned debug binary has a new signature after every rebuild, so
# the Keychain asks again whether it may read the account password. Set
# NOMAILER_SIGN_IDENTITY to a code-signing identity (a name or SHA-1 hash from
# `security find-identity -v -p codesigning`) and every build carries the same
# designated requirement, so an "Always Allow" survives rebuilds.
#
# On macOS the binary is wrapped in a minimal app bundle (<target dir>/debug/nomailer.app)
# and run from inside it, so the Dock shows the app icon and name: Tauri sets the
# Dock icon itself only in dev builds, which the custom-protocol feature turns off.
# Environment variables such as NOMAILER_DATA_DIR still apply.
#
# Plain bash, compatible with the bash 3.2 that ships with macOS.
set -eu

cd "$(dirname "$0")/.."

RUN=1
for arg in "$@"; do
  case "$arg" in
    --no-run) RUN=0 ;;
    -h | --help)
      sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "error: unknown option: $arg (try --help)" >&2
      exit 2
      ;;
  esac
done

# Cargo may be configured to put build output outside the checkout
# (CARGO_TARGET_DIR or build.target-dir), so ask it where the output goes.
TARGET_DIR=$(cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
BINARY="$TARGET_DIR/debug/nomailer-desktop"
# Keep in step with "identifier" in apps/desktop/tauri.conf.json.
IDENTIFIER=com.vnappmob.nomailer

npm --prefix ui run build
cargo build -p nomailer-desktop --features custom-protocol

if [ "$(uname -s)" = "Darwin" ]; then
  APP="$TARGET_DIR/debug/nomailer.app"
  rm -rf "$APP"
  mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
  cp "$BINARY" "$APP/Contents/MacOS/nomailer-desktop"
  cp apps/desktop/icons/icon.icns "$APP/Contents/Resources/icon.icns"
  # Help > Open-source Licences opens this file.
  node scripts/third-party-notices.mjs "$APP/Contents/Resources/THIRD-PARTY-NOTICES.txt"
  cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>NoMailer</string>
  <key>CFBundleDisplayName</key><string>NoMailer</string>
  <key>CFBundleExecutable</key><string>nomailer-desktop</string>
  <key>CFBundleIdentifier</key><string>$IDENTIFIER</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
  BINARY="$APP/Contents/MacOS/nomailer-desktop"

  if [ -n "${NOMAILER_SIGN_IDENTITY:-}" ]; then
    codesign --force --sign "$NOMAILER_SIGN_IDENTITY" --identifier "$IDENTIFIER" "$APP"
    echo "signed $APP"
  else
    echo "unsigned build: set NOMAILER_SIGN_IDENTITY (see 'security find-identity -v -p codesigning') to keep Keychain approvals across rebuilds"
  fi
fi

if [ "$RUN" -eq 1 ]; then
  exec "$BINARY"
fi
