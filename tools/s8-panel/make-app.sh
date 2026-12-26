#!/bin/bash
# Compila S8 Panel y lo instala como app en ~/Applications.
set -e
cd "$(dirname "$0")"
cargo build --release
APP="$HOME/Applications/S8 Panel.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/s8-panel "$APP/Contents/MacOS/"
ICON="../../S8 Bridge icon.png"
if [ -f "$ICON" ]; then
  sips -s format icns "$ICON" --out "$APP/Contents/Resources/AppIcon.icns" >/dev/null 2>&1 || true
fi
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>S8 Panel</string>
  <key>CFBundleDisplayName</key><string>S8 Panel</string>
  <key>CFBundleIdentifier</key><string>do.groove.s8-panel</string>
  <key>CFBundleExecutable</key><string>s8-panel</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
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
