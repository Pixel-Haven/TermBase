#!/usr/bin/env bash
# TermBase macOS Standalone Developer ID Signing, Designated Requirement Pinning & DMG Bundler
# Ensures OTA updates never trigger repeated macOS Keychain access prompts (AGENTS.md §6).
set -euo pipefail

APP_NAME="TermBase"
BUNDLE_ID="app.termbase.macos"
VERSION="${VERSION:-1.0.0}"
TEAM_ID="${APPLE_TEAM_ID:?Set APPLE_TEAM_ID (e.g. XXXXXXXXXX)}"
SIGNING_IDENTITY="${APPLE_DEVELOPER_ID:?Set APPLE_DEVELOPER_ID (Developer ID Application: ...)}"
DIST_DIR="${DIST_DIR:-apple/dist}"
APP_BUNDLE="${DIST_DIR}/${APP_NAME}.app"
DMG_PATH="${DIST_DIR}/${APP_NAME}-${VERSION}-macos-arm64.dmg"

echo "==> 1. Building Release Rust tb-ffi static library"
cargo build --release -p tb-ffi

echo "==> 2. Building Release TermBaseMac Swift executable"
swift build --package-path apple -c release --product TermBaseMac

echo "==> 3. Assembling ${APP_BUNDLE}"
rm -rf "${APP_BUNDLE}" "${DMG_PATH}"
mkdir -p "${APP_BUNDLE}/Contents/MacOS" "${APP_BUNDLE}/Contents/Resources"
cp apple/.build/release/TermBaseMac "${APP_BUNDLE}/Contents/MacOS/${APP_NAME}"

cat > "${APP_BUNDLE}/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleExecutable</key><string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

ENTITLEMENTS="${DIST_DIR}/TermBase.entitlements"
cat > "${ENTITLEMENTS}" <<ENT
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.hardened-runtime</key><true/>
  <key>keychain-access-groups</key>
  <array>
    <string>${TEAM_ID}.app.termbase.shared</string>
  </array>
</dict>
</plist>
ENT

DESIGNATED_REQ="=designated => identifier \"${BUNDLE_ID}\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.13] /* exists */ and certificate leaf[subject.OU] = \"${TEAM_ID}\""

echo "==> 4. Signing with Developer ID + pinned designated requirement & Keychain access group"
codesign --force --options runtime --timestamp \
  --entitlements "${ENTITLEMENTS}" \
  --requirements "${DESIGNATED_REQ}" \
  --sign "${SIGNING_IDENTITY}" \
  "${APP_BUNDLE}"

echo "==> 5. Verifying signature and designated requirement"
codesign --verify --deep --strict --verbose=2 "${APP_BUNDLE}"
codesign -d -r- "${APP_BUNDLE}"

echo "==> 6. Creating signed DMG at ${DMG_PATH}"
hdiutil create -volname "${APP_NAME}" -srcfolder "${APP_BUNDLE}" -ov -format UDZO "${DMG_PATH}"
codesign --force --timestamp --sign "${SIGNING_IDENTITY}" "${DMG_PATH}"
shasum -a 256 "${DMG_PATH}"
