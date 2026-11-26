#!/bin/sh
# Build a release binary and wrap it in GitSquid.app (in ./dist).
# Usage: scripts/package-macos.sh            (current architecture)
#        UNIVERSAL=1 scripts/package-macos.sh (Apple Silicon + Intel)
set -eu
cd "$(dirname "$0")/.."

if [ "${UNIVERSAL:-0}" = "1" ]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  BIN=target/gitsquid-universal
  lipo -create -output "$BIN" \
    target/aarch64-apple-darwin/release/gitsquid \
    target/x86_64-apple-darwin/release/gitsquid
else
  cargo build --release
  BIN=target/release/gitsquid
fi

# Icons are generated from assets/gitsquid-logo.png (see examples/make_icons.rs).
if [ ! -f assets/GitSquid.icns ]; then
  cargo run --release --example make_icons
  iconutil -c icns assets/GitSquid.iconset -o assets/GitSquid.icns
fi

APP=dist/GitSquid.app
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/gitsquid"
cp assets/GitSquid.icns "$APP/Contents/Resources/GitSquid.icns"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# Keep in sync with src/branding.rs (APP_ID).
BUNDLE_ID="local.gitsquid.GitSquid"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>GitSquid</string>
  <key>CFBundleDisplayName</key><string>GitSquid</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>gitsquid</string>
  <key>CFBundleIconFile</key><string>GitSquid</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
# Ad-hoc signature so Gatekeeper on this Mac accepts the local build.
codesign --force --deep --sign - "$APP" 2>/dev/null || true
echo "Built $APP"
