#!/usr/bin/env bash
# Builds an unsigned macOS bundle (NoMailer.app) and disk image (NoMailer.dmg).
#
#   scripts/build-bundle.sh [--app-only] [output-dir]     default output: target/bundle
#
# --app-only stops after assembling NoMailer.app (no signature, no disk image).
#
# This is for local testing. Signed, notarized releases for macOS, Windows and
# Linux are built by .github/workflows/release.yml with the Tauri CLI (D54).
# The bundle made here is not signed or notarized, so Gatekeeper blocks the first launch: right-click the app, choose Open, and
# confirm. It assembles the bundle directly instead of using the Tauri CLI, so
# nothing beyond the normal build requirements is needed. Run it on macOS.
#
# Plain bash, compatible with the bash 3.2 that ships with macOS.
set -eu

cd "$(dirname "$0")/.."

if [ "$(uname -s)" != "Darwin" ]; then
  echo "error: this script builds a macOS bundle and must run on macOS" >&2
  exit 1
fi

APP_ONLY=0
if [ "${1:-}" = "--app-only" ]; then
  APP_ONLY=1
  shift
fi
OUT="${1:-target/bundle}"
# The product name (D75); keep in step with "productName" in apps/desktop/tauri.conf.json.
NAME=NoMailer
# The executable keeps the binary name, as in the bundles the Tauri CLI makes.
EXECUTABLE=nomailer-desktop
# Keep in step with "identifier" in apps/desktop/tauri.conf.json.
IDENTIFIER=com.vnappmob.nomailer
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

npm --prefix ui ci
npm --prefix ui run build
cargo build --release -p nomailer-desktop --features custom-protocol
# Cargo may be configured to put build output outside the checkout
# (CARGO_TARGET_DIR or build.target-dir), so ask it where the output goes.
TARGET_DIR=$(cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')

APP="$OUT/$NAME.app"
rm -rf "$APP" "$OUT/$NAME.dmg" "$OUT/dmg-staging"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET_DIR/release/nomailer-desktop" "$APP/Contents/MacOS/$EXECUTABLE"
cp apps/desktop/icons/icon.icns "$APP/Contents/Resources/icon.icns"
# Licence texts of every bundled dependency; Help > Open-source Licences opens it (D19, D25).
node scripts/third-party-notices.mjs "$APP/Contents/Resources/THIRD-PARTY-NOTICES.txt"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleExecutable</key><string>$EXECUTABLE</string>
  <key>CFBundleIdentifier</key><string>$IDENTIFIER</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

if [ "$APP_ONLY" = 1 ]; then
  echo "assembled $APP (not signed)"
  exit 0
fi

# Ad-hoc signature: gives the bundle a consistent identity; it is not a
# Developer ID signature and does not satisfy Gatekeeper.
codesign --force --deep --sign - --identifier "$IDENTIFIER" "$APP"

mkdir -p "$OUT/dmg-staging"
cp -R "$APP" "$OUT/dmg-staging/"
ln -s /Applications "$OUT/dmg-staging/Applications"
hdiutil create -volname "$NAME" -srcfolder "$OUT/dmg-staging" -ov -format UDZO "$OUT/$NAME.dmg"
rm -rf "$OUT/dmg-staging"

echo "built $APP and $OUT/$NAME.dmg (unsigned: right-click the app, choose Open)"
