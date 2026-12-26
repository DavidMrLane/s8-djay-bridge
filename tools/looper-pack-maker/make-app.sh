#!/bin/bash
# Compila Looper Pack Maker y lo instala como app en ~/Applications.
set -e
cd "$(dirname "$0")"
cargo build --release
APP="$HOME/Applications/Looper Pack Maker.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/looper-pack-maker "$APP/Contents/MacOS/"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Looper Pack Maker</string>
  <key>CFBundleDisplayName</key><string>Looper Pack Maker</string>
  <key>CFBundleIdentifier</key><string>do.groove.looper-pack-maker</string>
  <key>CFBundleExecutable</key><string>looper-pack-maker</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --deep -s - "$APP"
echo "Instalada en: $APP"
open "$APP"
